//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ConvertMethodCallToUFCSIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::TextRange;
use rover_core::import::Type as ImportContextType;
use rover_core::presentation::TypeRenderingExt;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{
    AnyRsTraitOrImpl, RsFunctionExt, RsMethodOrFieldExt, RsNamedElement, RsReferenceElement,
    RsSelfParameterExt,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::impl_lookup::TraitImplSource;
use rover_core::resolve::ref_::rs_method_call_reference_impl::MethodResolveVariant;
use rover_core::types::extensions::{ExtensionsPsiElementExt, ExtensionsRsExprExt};
use rover_core::types::ty::{Mutability, Ty, TyKind};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsCallExpr, RsExpr, RsFunction, RsMethodCall};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxHashSet;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::inspections::import::auto_import_fix::AutoImportFix;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiModificationUtil;
use crate::utils::import::ImportUtilsImportCandidateExt;

/// Converts a method call `a.foo(b)` into a call in the universal function call syntax,
/// `Type::foo(&a, b)`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ConvertMethodCallToUFCSIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConvertMethodCallToUFCSIntentionContext {
    pub method_call: PsiNode<RsMethodCall>,
    pub function: PsiNode<RsFunction>,
    pub method_variants: Vec<MethodResolveVariant>,
}

impl RsElementBaseIntentionAction for ConvertMethodCallToUFCSIntention {
    type Ctx = ConvertMethodCallToUFCSIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.convert.to.ufcs", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<ConvertMethodCallToUFCSIntentionContext> {
        let method_call = PsiNode::new(RsMethodCall::cast(element.parent()?)?);
        let function = method_call
            .reference(db)?
            .resolve(db)?
            .cast::<PsiNode<RsFunction>>()?;
        let method_variants = method_call
            .inference(db)
            .map(|inference| inference.get_resolved_method(&method_call))
            .unwrap_or_default();
        if method_variants.is_empty() {
            return None;
        }
        let parent_dot = method_call.parent_dot_expr(db);
        if !PsiModificationUtil::can_replace(db, &SyntaxElement::Node(parent_dot.syntax(db))) {
            return None;
        }
        Some(ConvertMethodCallToUFCSIntentionContext {
            method_call,
            function,
            method_variants,
        })
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: ConvertMethodCallToUFCSIntentionContext,
    ) {
        let db = ctx.db;
        let method_call = &applicable.method_call;
        let function = &applicable.function;
        let Some(function_name) = function.name(db) else {
            return;
        };

        let factory = RsPsiFactory::new();

        let Some(self_type) = get_self_type(db, function) else {
            return;
        };
        let receiver = method_call.receiver(db);
        let prefix = get_self_argument_prefix(db, self_type, &receiver);
        let self_argument = factory.create_expression(&format!("{prefix}{}", receiver.text(db)));

        let arguments = std::iter::once(self_argument)
            .chain(
                method_call
                    .syntax_node(db)
                    .value_argument_list()
                    .into_iter()
                    .flat_map(|list| list.expr_list()),
            )
            .collect::<Vec<_>>();
        let owner_name = get_owner_name(db, &applicable.method_variants);
        let ufcs = factory.create_assoc_function_call(&owner_name, &function_name, &arguments);

        let parent_dot = method_call.parent_dot_expr(db).syntax(db);
        let Some(file_id) = parent_dot.file_id() else {
            return;
        };
        let range = TextRange::at(
            parent_dot.text_range().start(),
            ufcs.syntax().text_range().len(),
        );
        let mut editor = SyntaxEditor::new(parent_dot.root());
        editor.replace(parent_dot, ufcs.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor).and_then(|()| ctx.commit()) {
            tracing::error!("cannot convert method call to UFCS: {error}");
            return;
        }

        let Some(inserted) = find_call_expr(db, file_id, range) else {
            return;
        };
        let Some(RsExpr::PathExpr(path_expr)) = inserted.syntax_node(db).expr() else {
            return;
        };
        let Some(path) = path_expr.path() else {
            return;
        };
        let Some(import_ctx) = AutoImportFix::find_applicable_context_rs_path(
            db,
            &PsiNode::new(path),
            ImportContextType::AutoImport,
        ) else {
            return;
        };
        let Some(candidate) = import_ctx.candidates.first() else {
            return;
        };
        let mut editor = SyntaxEditor::new(inserted.syntax(db).root());
        candidate.import(db, &mut editor, &inserted);
        if let Err(error) = ctx.add_syntax_edit(editor).and_then(|()| ctx.commit()) {
            tracing::error!("cannot import the type of the UFCS call: {error}");
        }
    }
}

fn find_call_expr(db: &RoverDb, file_id: FileId, range: TextRange) -> Option<PsiNode<RsCallExpr>> {
    let root = db.rust_syntax(file_id)?;
    let token = root.token_at_offset(range.start()).right_biased()?;
    token
        .parent_ancestors()
        .filter_map(RsCallExpr::cast)
        .find(|call| call.syntax().text_range() == range)
        .map(PsiNode::new)
}

/// The type or trait the function of the call is qualified with, preferring a variant from an
/// explicit impl.
fn get_owner_name(db: &RoverDb, method_variants: &[MethodResolveVariant]) -> String {
    let Some(variant) = method_variants
        .iter()
        .min_by_key(|it| u8::from(!matches!(it.source, TraitImplSource::ExplicitImpl(_))))
    else {
        tracing::error!("method not resolved to any variant");
        return String::new();
    };

    let render_type = |ty: &Ty| {
        ty.render_insertion_safe(
            db,
            None,
            usize::MAX,
            &FxHashSet::default(),
            false,
            false,
            true,
            true,
        )
    };

    let type_ = &variant.self_ty;
    match type_.kind() {
        TyKind::Anon(_) | TyKind::TraitObject(_) => match variant.source.value() {
            AnyRsTraitOrImpl::TraitItem(trait_item) => trait_item.name(db).map(|it| it.to_string()),
            _ => None,
        }
        .unwrap_or_else(|| render_type(type_)),
        _ => render_type(type_),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum SelfType {
    Move,
    Ref,
    RefMut,
}

fn get_self_type(db: &RoverDb, function: &PsiNode<RsFunction>) -> Option<SelfType> {
    let self_parameter = function.self_parameter(db)?;
    Some(if !self_parameter.is_ref(db) {
        SelfType::Move
    } else if self_parameter.mutability(db) == Mutability::Mutable {
        SelfType::RefMut
    } else {
        SelfType::Ref
    })
}

/// What to put before the receiver to pass it as the `self` argument.
fn get_self_argument_prefix(
    db: &RoverDb,
    self_type: SelfType,
    receiver: &PsiNode<RsExpr>,
) -> &'static str {
    let is_reference = matches!(receiver.type_(db).kind(), TyKind::Reference(_));
    match self_type {
        SelfType::Move => "",
        SelfType::Ref if is_reference => "",
        SelfType::Ref => "&",
        SelfType::RefMut if is_reference => "",
        SelfType::RefMut => "&mut ",
    }
}
