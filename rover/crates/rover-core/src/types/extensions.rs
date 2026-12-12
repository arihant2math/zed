//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/Extensions.kt

use std::sync::Arc;

use rover_base::openapiext::Testmark;
use rover_db::RoverDb;
use rover_db::cache::{CacheKey, CacheNs};
use rover_db::relocate::Relocate;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlock, RsCallExpr, RsConstant, RsDotExpr, RsExpr, RsFieldLookup, RsIndexExpr, RsMethodCall,
    RsPat, RsPatBinding, RsPatField, RsPath, RsPathExpr, RsStructLiteral, RsStructLiteralField,
    RsTypeReference,
};
use rover_syntax::red::{SyntaxNode, SyntaxToken, TokenAtOffset};

use crate::dfa::borrowck::BorrowCheckContext;
use crate::dfa::borrowck::BorrowCheckResult;
use crate::dfa::liveness::{Liveness, LivenessContext};
use crate::dfa::{Cmt, ControlFlowGraph, MemoryCategorizationContext};
use crate::mir::borrowck::{MirBorrowCheckResult, do_mir_borrow_check};
use crate::mir::extensions::ExtensionsExt as _;
use crate::psi::completion_utils::{CopyRelocation, copy_relocation, original_file};
use crate::psi::element::{
    AnyRsElement, AnyRsInferenceContextOwner, FromPsiNode, PsiElement, PsiNode, PsiNodeRepr,
    RsElement, RsNode,
};
use crate::psi::ext::{
    AnyRsGenericDeclaration, AnyRsItemElement, AnyRsTraitOrImpl, AnyRsTypeDeclarationElement,
    CfgUtilsExt as _, RsAbstractableExt, RsGenericDeclarationExt, RsIndexExprExt,
    RsInferenceContextOwnerExt, RsNamedElement, RsReferenceElement, RsStructLiteralFieldExt,
    RsTraitOrImpl, RsTypeDeclarationElement, RsTypeReferenceExt,
};
use crate::resolve::ImplLookup;
use crate::resolve::known_items::*;
use crate::types::infer::{
    Adjustment, ExpectedType, FoldExt as _, RsInferenceContext, RsInferenceData, RsInferenceResult,
    TyLowering, infer_types_in,
};
use crate::types::regions::get_region_scope_tree;
use crate::types::ty::ty::{Ty, TyTypeParameter};

const TYPE_INFERENCE_KEY: CacheNs = CacheNs::new("org.rust.lang.core.types.TYPE_INFERENCE_KEY");
const BORROW_CHECKER_KEY: CacheNs = CacheNs::new("org.rust.lang.core.types.BORROW_CHECKER_KEY");
const MIR_BORROW_CHECKER_KEY: CacheNs =
    CacheNs::new("org.rust.lang.core.types.MIR_BORROW_CHECKER_KEY");
const CONTROL_FLOW_KEY: CacheNs = CacheNs::new("org.rust.lang.core.types.CONTROL_FLOW_KEY");
const LIVENESS_KEY: CacheNs = CacheNs::new("org.rust.lang.core.types.LIVENESS_KEY");

pub trait ExtensionsRsTypeReferenceExt {
    /// The type of the type reference without normalization of normalizable associated type
    /// projections.
    ///
    /// Consider the code:
    ///
    /// ```text
    /// struct S;
    /// trait Trait { type Type; }
    /// impl Trait for S { type Type = i32; }
    /// type A = <S as Trait>::Type;
    ///                      //^ The type reference
    /// ```
    ///
    /// `raw_type` returns the projection `<S as Trait>::Type` for the type reference in this
    /// case. If you need `i32` instead, use [`ExtensionsRsTypeReferenceExt::norm_type`].
    fn raw_type(&self, db: &RoverDb) -> Ty;

    /// The type of the type reference with normalization of normalizable associated type
    /// projections.
    fn norm_type(&self, db: &RoverDb) -> Ty;

    fn norm_type_impl_lookup(&self, db: &RoverDb, impl_lookup: &ImplLookup<'_>) -> Ty;

    fn norm_type_rs_inference_context<'db>(
        &self,
        db: &RoverDb,
        ctx: &RsInferenceContext<'db>,
        lookup: &ImplLookup<'db>,
    ) -> Ty;

    fn lifetime_elidable(&self, db: &RoverDb) -> bool;
}

impl ExtensionsRsTypeReferenceExt for PsiNode<RsTypeReference> {
    fn raw_type(&self, db: &RoverDb) -> Ty {
        TyLowering::lower_type_reference(db, self)
    }

    fn norm_type(&self, db: &RoverDb) -> Ty {
        let raw_type = self.raw_type(db);
        if raw_type.has_ty_projection() {
            // Creating the lookup is slow
            let lookup = self.impl_lookup(db);
            lookup
                .ctx()
                .fully_normalize_associated_types_in(&lookup, &raw_type)
        } else {
            raw_type
        }
    }

    fn norm_type_impl_lookup(&self, db: &RoverDb, impl_lookup: &ImplLookup<'_>) -> Ty {
        self.norm_type_rs_inference_context(db, impl_lookup.ctx(), impl_lookup)
    }

    fn norm_type_rs_inference_context<'db>(
        &self,
        db: &RoverDb,
        ctx: &RsInferenceContext<'db>,
        lookup: &ImplLookup<'db>,
    ) -> Ty {
        ctx.fully_normalize_associated_types_in(lookup, &self.raw_type(db))
    }

    fn lifetime_elidable(&self, db: &RoverDb) -> bool {
        let Some(type_owner) = RsTypeReferenceExt::owner(self, db).parent(db) else {
            return true;
        };
        let is_associated_constant = type_owner
            .cast::<RsConstant>()
            .is_some_and(|it| RsAbstractableExt::owner(&it, db).is_impl_or_trait());
        !matches!(
            type_owner.kind(),
            SyntaxKind::NAMED_FIELD_DECL | SyntaxKind::TUPLE_FIELD_DECL | SyntaxKind::TYPE_ALIAS
        ) && !is_associated_constant
    }
}

/// The inference result of `owner`, cached until the Rust structure or the tree of `owner`
/// changes.
pub fn self_inference_result(
    db: &RoverDb,
    owner: &AnyRsInferenceContextOwner,
) -> Arc<RsInferenceResult> {
    if matches!(owner, AnyRsInferenceContextOwner::Path(_))
        && let Some(parent) = owner.parent(db)
        && !is_allowed_path_parent(&parent)
    {
        return Arc::new(RsInferenceResult::empty());
    }
    let key = CacheKey::new(TYPE_INFERENCE_KEY, owner.node_key());
    let deps = owner.create_cached_result(db, ()).1;
    db.cached_relocatable(key, deps, || {
        let copy = match owner.psi().repr() {
            PsiNodeRepr::Ast(node) => Some(node.syntax().clone()),
            PsiNodeRepr::Stub { .. } => None,
        };
        let Some(copy) = copy.filter(|it| original_file(it).is_some()) else {
            return infer_types_in(db, owner);
        };
        if let Some(result) = original_inference_moved_to_copy(db, &copy) {
            InferenceTestmarks::ORIGINAL_REUSED_FOR_FILE_COPY.hit();
            return result;
        }
        InferenceTestmarks::FILE_COPY_INFERRED.hit();
        infer_types_in(db, owner)
    })
}

pub struct InferenceTestmarks;

impl InferenceTestmarks {
    /// The types of an element of a file copy, like the one completion runs on, are inferred.
    pub const FILE_COPY_INFERRED: Testmark = Testmark::new("InferenceTestmarks.FileCopyInferred");
    /// The cached inference result of the original of an element of a file copy is moved to
    /// the copy instead.
    pub const ORIGINAL_REUSED_FOR_FILE_COPY: Testmark =
        Testmark::new("InferenceTestmarks.OriginalReusedForFileCopy");
}

/// The inference result of the original of `copy`, an inference context owner of a
/// completion file copy, moved to `copy`: completion would otherwise infer the types of the
/// whole function again only because of the identifier inserted at the caret. The original
/// stands for the copy only if the insertion keeps the structure of the owner (see
/// [`copy_relocation`]) and the identifier it extends refers to nothing in the original, so
/// that the original infers it as unknown just as the copy infers the dummy identifier.
fn original_inference_moved_to_copy(
    db: &RoverDb,
    copy: &SyntaxNode,
) -> Option<Arc<RsInferenceResult>> {
    let relocation = copy_relocation(db, copy)?;
    let original_owner = AnyRsInferenceContextOwner::from_psi_node(PsiNode::new(RsNode::from(
        relocation.original.clone(),
    )))?;
    let original = self_inference_result(db, &original_owner);
    if extended_identifier_refers(db, &relocation, &original) {
        return None;
    }
    original.relocate(&relocation.relocation)
}

/// Whether the identifier of the original the inserted text is appended or prepended to
/// refers to something, or may change its meaning in a way not known here.
fn extended_identifier_refers(
    db: &RoverDb,
    relocation: &CopyRelocation,
    original: &RsInferenceResult,
) -> bool {
    let tokens = match relocation
        .original
        .token_at_offset(relocation.insertion_offset)
    {
        TokenAtOffset::None => vec![],
        TokenAtOffset::Single(token) => vec![token],
        TokenAtOffset::Between(left, right) => vec![left, right],
    };
    let offset = relocation.insertion_offset;
    tokens.into_iter().any(|token| {
        let range = token.text_range();
        let text = token.text();
        let extended = if range.end() == offset {
            text.ends_with(is_identifier_part)
        } else if range.start() == offset {
            text.starts_with(is_identifier_part)
        } else {
            false
        };
        extended && token_refers(db, &token, original)
    })
}

fn is_identifier_part(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn token_refers(db: &RoverDb, token: &SyntaxToken, original: &RsInferenceResult) -> bool {
    let Some(parent) = token.parent() else {
        return true;
    };
    if let Some(path) = RsPath::cast(parent.clone()) {
        if let Some(path_expr) = parent.parent().and_then(RsPathExpr::cast) {
            return !original
                .get_resolved_path(&PsiNode::new(path_expr))
                .is_empty();
        }
        return RsReferenceElement::reference(&PsiNode::new(path), db)
            .and_then(|it| it.resolve(db))
            .is_some();
    }
    if let Some(field_lookup) = RsFieldLookup::cast(parent.clone()) {
        return !original
            .get_resolved_field(&PsiNode::new(field_lookup))
            .is_empty();
    }
    if let Some(method_call) = RsMethodCall::cast(parent.clone()) {
        return !original
            .get_resolved_method(&PsiNode::new(method_call))
            .is_empty();
    }
    if let Some(binding) = RsPatBinding::cast(parent) {
        return RsReferenceElement::reference(&PsiNode::new(binding), db)
            .and_then(|it| it.resolve(db))
            .is_some();
    }
    true
}

/// The value cached for `owner` until the dependencies of its inference results change.
fn cached_for_owner<T: Clone + Send + Sync + 'static>(
    db: &RoverDb,
    owner: &AnyRsInferenceContextOwner,
    ns: CacheNs,
    compute: impl FnOnce() -> T,
) -> T {
    let key = CacheKey::new(ns, owner.node_key());
    let deps = owner.create_cached_result(db, ()).1;
    db.cached(key, deps, compute)
}

/// Like [`cached_for_owner`], but the value outlives the edits of the file of `owner` that
/// leave `owner` untouched, like [`self_inference_result`].
fn cached_relocatable_for_owner<T: Relocate + Clone + Send + Sync + 'static>(
    db: &RoverDb,
    owner: &AnyRsInferenceContextOwner,
    ns: CacheNs,
    compute: impl FnOnce() -> T,
) -> T {
    let key = CacheKey::new(ns, owner.node_key());
    let deps = owner.create_cached_result(db, ()).1;
    db.cached_relocatable(key, deps, compute)
}

pub trait ExtensionsRsInferenceContextOwnerExt {
    fn self_inference_result(&self, db: &RoverDb) -> Arc<RsInferenceResult>;

    fn borrow_check_result(&self, db: &RoverDb) -> Option<Arc<BorrowCheckResult>>;

    fn mir_borrow_check_result(&self, db: &RoverDb) -> Option<Arc<MirBorrowCheckResult>>;

    fn control_flow_graph(&self, db: &RoverDb) -> Option<Arc<ControlFlowGraph>>;

    fn liveness(&self, db: &RoverDb) -> Option<Arc<Liveness>>;
}

impl ExtensionsRsInferenceContextOwnerExt for AnyRsInferenceContextOwner {
    fn self_inference_result(&self, db: &RoverDb) -> Arc<RsInferenceResult> {
        self_inference_result(db, self)
    }

    fn borrow_check_result(&self, db: &RoverDb) -> Option<Arc<BorrowCheckResult>> {
        cached_relocatable_for_owner(db, self, BORROW_CHECKER_KEY, || {
            if !self.exists_after_expansion(db) {
                return None;
            }
            let bccx = BorrowCheckContext::build_for(db, self)?;
            Some(Arc::new(bccx.check()))
        })
    }

    fn mir_borrow_check_result(&self, db: &RoverDb) -> Option<Arc<MirBorrowCheckResult>> {
        cached_relocatable_for_owner(db, self, MIR_BORROW_CHECKER_KEY, || {
            if !self.exists_after_expansion(db) {
                return None;
            }
            let mir_body = self.mir_body(db)?;
            Some(Arc::new(do_mir_borrow_check(db, &mir_body)))
        })
    }

    fn control_flow_graph(&self, db: &RoverDb) -> Option<Arc<ControlFlowGraph>> {
        cached_for_owner(db, self, CONTROL_FLOW_KEY, || {
            if !self.exists_after_expansion(db) {
                return None;
            }
            let region_scope_tree = Arc::new(get_region_scope_tree(db, self));
            let body = self.body(db)?.cast::<PsiNode<RsBlock>>()?;
            Some(Arc::new(ControlFlowGraph::build_for(
                db,
                &body,
                region_scope_tree,
            )))
        })
    }

    fn liveness(&self, db: &RoverDb) -> Option<Arc<Liveness>> {
        cached_relocatable_for_owner(db, self, LIVENESS_KEY, || {
            if !self.exists_after_expansion(db) {
                return None;
            }
            let context = LivenessContext::build_for(db, self)?;
            Some(Arc::new(context.check()))
        })
    }
}

pub trait ExtensionsPsiElementExt {
    /// The innermost context that owns the type inference of the element.
    fn inference_context_owner(&self, db: &RoverDb) -> Option<AnyRsInferenceContextOwner>;

    fn inference(&self, db: &RoverDb) -> Option<Arc<RsInferenceResult>>;
}

impl<T: PsiElement + ?Sized> ExtensionsPsiElementExt for T {
    fn inference_context_owner(&self, db: &RoverDb) -> Option<AnyRsInferenceContextOwner> {
        let mut contexts = self.contexts(db).peekable();
        while let Some(it) = contexts.next() {
            let Some(owner) = AnyRsInferenceContextOwner::from_psi_node(it) else {
                continue;
            };
            if !matches!(owner, AnyRsInferenceContextOwner::Path(_))
                || contexts.peek().is_some_and(is_allowed_path_parent)
            {
                return Some(owner);
            }
        }
        None
    }

    fn inference(&self, db: &RoverDb) -> Option<Arc<RsInferenceResult>> {
        self.inference_context_owner(db)
            .map(|owner| self_inference_result(db, &owner))
    }
}

fn is_allowed_path_parent(element: &PsiNode<RsNode>) -> bool {
    matches!(
        element.kind(),
        SyntaxKind::PATH_TYPE
            | SyntaxKind::TRAIT_REF
            | SyntaxKind::STRUCT_LITERAL
            | SyntaxKind::ASSOC_TYPE_BINDING
            | SyntaxKind::PATH
    )
}

pub trait ExtensionsRsPatBindingExt {
    fn type_(&self, db: &RoverDb) -> Ty;
}

impl ExtensionsRsPatBindingExt for PsiNode<RsPatBinding> {
    fn type_(&self, db: &RoverDb) -> Ty {
        self.inference(db)
            .map_or_else(Ty::unknown, |it| it.get_binding_type(db, self))
    }
}

pub trait ExtensionsRsPatExt {
    fn type_(&self, db: &RoverDb) -> Ty;
}

impl ExtensionsRsPatExt for PsiNode<RsPat> {
    fn type_(&self, db: &RoverDb) -> Ty {
        self.inference(db)
            .map_or_else(Ty::unknown, |it| it.get_pat_type(self))
    }
}

pub trait ExtensionsRsPatFieldExt {
    fn type_(&self, db: &RoverDb) -> Ty;
}

impl ExtensionsRsPatFieldExt for PsiNode<RsPatField> {
    fn type_(&self, db: &RoverDb) -> Ty {
        self.inference(db)
            .map_or_else(Ty::unknown, |it| it.get_pat_field_type(self))
    }
}

pub trait ExtensionsRsExprExt {
    fn type_(&self, db: &RoverDb) -> Ty;

    /// The type of the expression after the adjustments applied to it, e.g. auto-borrows.
    fn adjusted_type(&self, db: &RoverDb) -> Ty;

    fn adjustments(&self, db: &RoverDb) -> Vec<Adjustment>;

    fn expected_type(&self, db: &RoverDb) -> Option<Ty>;

    fn expected_type_coercable(&self, db: &RoverDb) -> Option<ExpectedType>;

    /// The element the expression refers to, e.g. the function of a call or the field of a
    /// field access.
    fn declaration(&self, db: &RoverDb) -> Option<AnyRsElement>;

    fn cmt(&self, db: &RoverDb) -> Option<Cmt>;

    fn is_mutable(&self, db: &RoverDb) -> bool;

    fn is_immutable(&self, db: &RoverDb) -> bool;
}

impl ExtensionsRsExprExt for PsiNode<RsExpr> {
    fn type_(&self, db: &RoverDb) -> Ty {
        self.inference(db)
            .map_or_else(Ty::unknown, |it| it.get_expr_type(self))
    }

    fn adjusted_type(&self, db: &RoverDb) -> Ty {
        self.adjustments(db)
            .pop()
            .map_or_else(|| self.type_(db), |it| it.target)
    }

    fn adjustments(&self, db: &RoverDb) -> Vec<Adjustment> {
        let element = AnyRsElement::from_psi_node(self.upcast())
            .expect("invariant: every expression is an AnyRsElement");
        self.inference(db)
            .map(|it| it.get_expr_adjustments(&element))
            .unwrap_or_default()
    }

    fn expected_type(&self, db: &RoverDb) -> Option<Ty> {
        self.expected_type_coercable(db).map(|it| it.ty)
    }

    fn expected_type_coercable(&self, db: &RoverDb) -> Option<ExpectedType> {
        self.inference(db).map(|it| it.get_expected_expr_type(self))
    }

    fn declaration(&self, db: &RoverDb) -> Option<AnyRsElement> {
        match self.kind() {
            SyntaxKind::PATH_EXPR => {
                let path = self.cast::<RsPathExpr>()?.path(db)?;
                path.reference(db)?.resolve(db)
            }
            SyntaxKind::DOT_EXPR => self.cast::<RsDotExpr>()?.expr(db)?.declaration(db),
            SyntaxKind::CALL_EXPR => self.cast::<RsCallExpr>()?.expr(db)?.declaration(db),
            SyntaxKind::INDEX_EXPR => self
                .cast::<RsIndexExpr>()?
                .container_expr(db)
                .declaration(db),
            SyntaxKind::STRUCT_LITERAL => {
                let path = self.cast::<RsStructLiteral>()?.path(db)?;
                path.reference(db)?.resolve(db)
            }
            _ => None,
        }
    }

    fn cmt(&self, db: &RoverDb) -> Option<Cmt> {
        let lookup = self.impl_lookup(db);
        let inference = self.inference(db)?;
        Some(MemoryCategorizationContext::new(&lookup, &*inference).process_expr(self))
    }

    fn is_mutable(&self, db: &RoverDb) -> bool {
        !self.type_(db).is_unknown() && self.cmt(db).is_some_and(|it| it.is_mutable())
    }

    fn is_immutable(&self, db: &RoverDb) -> bool {
        !self.type_(db).is_unknown() && self.cmt(db).is_some_and(|it| !it.is_mutable())
    }
}

pub trait ExtensionsRsStructLiteralFieldExt {
    fn type_(&self, db: &RoverDb) -> Ty;

    fn adjustments(&self, db: &RoverDb) -> Vec<Adjustment>;
}

impl ExtensionsRsStructLiteralFieldExt for PsiNode<RsStructLiteralField> {
    fn type_(&self, db: &RoverDb) -> Ty {
        let ty = if self.is_shorthand(db) {
            self.resolve_to_binding(db).map(|it| it.type_(db))
        } else {
            self.syntax_node(db)
                .expr()
                .map(|it| PsiNode::new(it).type_(db))
        };
        ty.unwrap_or_else(Ty::unknown)
    }

    fn adjustments(&self, db: &RoverDb) -> Vec<Adjustment> {
        let Some(element) = AnyRsElement::from_psi_node(self.upcast()) else {
            return Vec::new();
        };
        self.inference(db)
            .map(|it| it.get_expr_adjustments(&element))
            .unwrap_or_default()
    }
}

pub trait ExtensionsRsTraitOrImplExt {
    /// The type of `Self` inside the trait or impl.
    fn self_type(&self, db: &RoverDb) -> Ty;
}

impl<T: RsTraitOrImpl + ?Sized> ExtensionsRsTraitOrImplExt for T {
    fn self_type(&self, db: &RoverDb) -> Ty {
        match AnyRsTraitOrImpl::from_psi_node(self.psi()) {
            Some(AnyRsTraitOrImpl::ImplItem(it)) => it
                .type_reference(db)
                .map_or_else(Ty::unknown, |it| it.raw_type(db)),
            Some(AnyRsTraitOrImpl::TraitItem(it)) => {
                let item = AnyRsItemElement::from_psi_node(it.upcast())
                    .expect("invariant: a trait is an item");
                TyTypeParameter::self_with_item(item).into()
            }
            None => {
                tracing::error!("`RsTraitOrImpl` is neither a trait nor an impl");
                Ty::unknown()
            }
        }
    }
}

pub trait ExtensionsRsElementExt {
    fn impl_lookup<'db>(&self, db: &'db RoverDb) -> ImplLookup<'db>;

    fn impl_lookup_and_known_items<'db>(&self, db: &'db RoverDb) -> (ImplLookup<'db>, KnownItems);
}

impl<T: RsElement> ExtensionsRsElementExt for T {
    fn impl_lookup<'db>(&self, db: &'db RoverDb) -> ImplLookup<'db> {
        ImplLookup::relative_to(db, self)
    }

    fn impl_lookup_and_known_items<'db>(&self, db: &'db RoverDb) -> (ImplLookup<'db>, KnownItems) {
        (self.impl_lookup(db), self.known_items(db))
    }
}

/// Conversions of possibly absent named elements, e.g. known items, to types.
pub trait ExtensionsRsNamedElementExt {
    /// The declared type of the element, unknown if it is absent or doesn't declare a type.
    fn as_ty(&self, db: &RoverDb) -> Ty;

    /// The declared type of the element with its type parameters bound to `subst`
    /// positionally.
    fn as_ty_with_subst(&self, db: &RoverDb, subst: &[Ty]) -> Ty;
}

impl<T: RsNamedElement> ExtensionsRsNamedElementExt for Option<T> {
    fn as_ty(&self, db: &RoverDb) -> Ty {
        type_declaration(self).map_or_else(Ty::unknown, |it| it.declared_type(db))
    }

    fn as_ty_with_subst(&self, db: &RoverDb, subst: &[Ty]) -> Ty {
        let Some(declaration) = type_declaration(self) else {
            return Ty::unknown();
        };
        let declared_type = declaration.declared_type(db);
        match AnyRsGenericDeclaration::from_psi_node(declaration.psi()) {
            Some(generic) => declared_type.substitute(&generic.with_subst(db, subst).subst),
            None => declared_type,
        }
    }
}

fn type_declaration<T: RsNamedElement>(element: &Option<T>) -> Option<AnyRsTypeDeclarationElement> {
    AnyRsTypeDeclarationElement::from_psi_node(element.as_ref()?.psi())
}

#[cfg(test)]
mod tests {
    use rover_base::ids::FileId;
    use rover_base::text::{TextRange, TextSize};
    use rover_db::Change;
    use rover_syntax::generated::nodes::RsFunction;
    use rover_syntax::text_edit::TextEdit;

    use super::*;
    use crate::crate_::CrateGraphService;
    use crate::crate_::impl_::crate_graph_service_impl::CrateGraphServiceImpl;
    use crate::psi::element::test_utils::{add_file, db_with_stubs};
    use crate::psi::rs_psi_manager::RsPsiManager;

    const TEXT: &str = "\
struct S;
fn consume(_s: S) {}
fn edited() {
    let a = 1;
}
fn checked(p: S) {
    let dead = 1;
    let s = S;
    consume(s);
    consume(s);
    consume(p);
    let late: S;
    consume(late);
}
";

    fn setup() -> Arc<RoverDb> {
        let db = Arc::new(db_with_stubs());
        RsPsiManager::install(&db);
        let crate_graph: Arc<dyn CrateGraphService> = Arc::new(CrateGraphServiceImpl::new(&db));
        db.register_service(crate_graph);
        db
    }

    fn function(db: &RoverDb, file: FileId, name: &str) -> AnyRsInferenceContextOwner {
        let function = db
            .rust_syntax(file)
            .unwrap()
            .descendants()
            .filter_map(RsFunction::cast)
            .find(|function| function.syntax().text().starts_with(&format!("fn {name}(")))
            .unwrap();
        AnyRsInferenceContextOwner::from_psi_node(PsiNode::new(function).upcast()).unwrap()
    }

    fn edit(db: &RoverDb, file: FileId, from: &str, to: &str) {
        let text = db.file_text(file).unwrap();
        let start = text.find(from).unwrap() as u32;
        let range = TextRange::at(TextSize::new(start), TextSize::of(from));
        let change = Change::new()
            .edit_file(file, TextEdit::replace(range, to))
            .clone();
        assert!(!db.apply_change(change).unwrap().rust_structure_changed);
    }

    /// Asserts that `element` is a node of the current version of `file`.
    fn assert_current(db: &RoverDb, file: FileId, element: &(impl PsiElement + std::fmt::Debug)) {
        let node = element.psi().try_syntax(db).unwrap();
        let root = node.ancestors().last().unwrap();
        assert_eq!(
            root.text(),
            *db.file_text(file).unwrap(),
            "{element:?} is stale"
        );
    }

    fn is_cached<T: Clone + Send + Sync + 'static>(
        db: &RoverDb,
        owner: &AnyRsInferenceContextOwner,
        ns: CacheNs,
    ) -> bool {
        let key = CacheKey::new(ns, owner.node_key());
        db.caches().get::<T>(db.revisions(), &key).is_some()
    }

    #[test]
    fn dfa_results_follow_edits_of_other_functions() {
        let db = setup();
        let file = add_file(&db, "/main.rs", TEXT);
        let checked = function(&db, file, "checked");
        let liveness = checked.liveness(&db).unwrap();
        let borrowck = checked.borrow_check_result(&db).unwrap();
        checked.mir_borrow_check_result(&db);
        assert!(!liveness.dead_declarations.is_empty());
        assert!(!borrowck.uses_of_uninitialized_variable.is_empty());

        edit(&db, file, "let a = 1;", "let a = 100;");
        let checked = function(&db, file, "checked");
        assert!(is_cached::<Option<Arc<Liveness>>>(
            &db,
            &checked,
            LIVENESS_KEY
        ));
        assert!(is_cached::<Option<Arc<BorrowCheckResult>>>(
            &db,
            &checked,
            BORROW_CHECKER_KEY
        ));
        assert!(is_cached::<Option<Arc<MirBorrowCheckResult>>>(
            &db,
            &checked,
            MIR_BORROW_CHECKER_KEY
        ));

        let liveness = checked.liveness(&db).unwrap();
        let fresh = LivenessContext::build_for(&db, &checked).unwrap().check();
        assert_eq!(*liveness, fresh);
        for dead in &liveness.dead_declarations {
            assert_current(&db, file, &dead.binding);
        }
        for (binding, usages) in &liveness.last_usages {
            assert_current(&db, file, binding);
            for usage in usages {
                assert_current(&db, file, usage);
            }
        }

        let borrowck = checked.borrow_check_result(&db).unwrap();
        let fresh = BorrowCheckContext::build_for(&db, &checked)
            .unwrap()
            .check();
        assert_eq!(borrowck.uses_of_moved_value, fresh.uses_of_moved_value);
        assert_eq!(
            borrowck.uses_of_uninitialized_variable,
            fresh.uses_of_uninitialized_variable
        );
        assert_eq!(borrowck.move_errors, fresh.move_errors);
        for error in &borrowck.uses_of_moved_value {
            assert_current(&db, file, &error.use_);
            assert_current(&db, file, &error.move_.element);
        }
        for error in &borrowck.uses_of_uninitialized_variable {
            assert_current(&db, file, &error.use_);
        }

        let mir_borrowck = checked.mir_borrow_check_result(&db);
        for element in mir_borrowck.iter().flat_map(|result| {
            result
                .uses_of_moved_value
                .iter()
                .chain(&result.uses_of_uninitialized_variable)
        }) {
            assert_current(&db, file, element);
        }
    }

    #[test]
    fn dfa_results_of_an_edited_function_are_recomputed() {
        let db = setup();
        let file = add_file(&db, "/main.rs", TEXT);
        let checked = function(&db, file, "checked");
        assert_eq!(checked.liveness(&db).unwrap().dead_declarations.len(), 1);

        edit(&db, file, "consume(p);", "consume(p);\n    let w = 2;");
        let checked = function(&db, file, "checked");
        assert!(!is_cached::<Option<Arc<Liveness>>>(
            &db,
            &checked,
            LIVENESS_KEY
        ));
        let liveness = checked.liveness(&db).unwrap();
        assert_eq!(liveness.dead_declarations.len(), 2);
        for dead in &liveness.dead_declarations {
            assert_current(&db, file, &dead.binding);
        }
    }
}
