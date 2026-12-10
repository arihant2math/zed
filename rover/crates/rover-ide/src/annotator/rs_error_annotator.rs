//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsErrorAnnotator.kt

use std::collections::BTreeMap;
use std::sync::Arc;

use indexmap::IndexMap;
use parking_lot::Mutex;
use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::openapiext::utils::is_unit_test_mode;
use rover_base::stdext::UtilsStrExt;
use rover_base::text::TextRange;
use rover_base::user_data::Key;
use rover_cargo::project::workspace::{Edition, PackageOrigin};
use rover_core::crate_::CrateRef;
use rover_core::lang_core::compiler_feature::{CompilerFeature, FeatureAvailability, FeatureState};
use rover_core::macros::macro_expansion_manager::{MacroExpansionMode, macro_expansion_manager};
use rover_core::macros::proc::proc_macro_application_service::ProcMacroApplicationService;
use rover_core::presentation::rs_psi_renderer::RsPsiRendererRsTraitRefExt;
use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::psi::builtin_attributes::RS_BUILTIN_ATTRIBUTES;
use rover_core::psi::element::{
    AnyRsElement, AnyRsInferenceContextOwner, AnyRsItemElement, AnyRsMod, AnyRsNamedElement,
    FromPsiNode, PsiElement, PsiNode, RsElement, RsFileNode, RsNode,
};
use rover_core::psi::ext::*;
use rover_core::psi::proc_macro_attribute::ProcMacroAttribute;
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::Namespace;
use rover_core::resolve::impl_lookup::ImplLookup;
use rover_core::resolve::known_items::KnownItemsRsElementExt;
use rover_core::resolve::name_resolution::resolve_label_reference;
use rover_core::resolve::namespace::{
    MACROS, NamespaceRsNamedElementExt, NamespaceRsUseSpeckExt, TYPES, TYPES_N_VALUES,
};
use rover_core::resolve::ref_::{RsPathReferenceImplExt, RsReference};
use rover_core::resolve::scope_entry::Namespaces;
use rover_core::stubs::common::{
    RsAttrProcMacroOwnerPsiOrStub, RsAttributeOwnerPsiOrStub, RsMetaItemPsiOrStub,
};
use rover_core::stubs::index::RsModulesIndex;
use rover_core::stubs::stub_implementations::{PathKind, RsStubPayload};
use rover_core::types::bound_element::BoundElement;
use rover_core::types::consts::const_::{BinaryOperator, BoolOp};
use rover_core::types::extensions::{
    ExtensionsRsElementExt, ExtensionsRsExprExt, ExtensionsRsTypeReferenceExt,
    self_inference_result,
};
use rover_core::types::infer::FoldExt;
use rover_core::types::substitution::{Substitution, TypeSubstExt};
use rover_core::types::trait_ref::TraitRef;
use rover_core::types::ty::{
    Mutability, RsCallable, Ty, TyInfer, TyInteger, TyKind, TyPointer, TyTypeParameter,
};
use rover_core::utils::evaluation::const_expr_evaluator::ConstExprEvaluatorRsExprExt;
use rover_core::utils::rs_diagnostic::{
    FixDescriptor, FunctionType, IdeFix, InvalidStartAttrError, QuickFixWithRange, RsDiagnostic,
    RsDiagnosticInspectionClass, RsDiagnosticKind, RsErrorCode, SUPPORTED_CALLING_CONVENTIONS,
    Severity, TypeError,
};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsArrayExpr, RsArrayType, RsBinaryExpr, RsBlockExpr, RsBreakExpr, RsCallExpr, RsCondition,
    RsConstParameter, RsConstant, RsContExpr, RsDotExpr, RsEnumBody, RsEnumItem, RsEnumVariant,
    RsExpr, RsExternAbi, RsExternCrateItem, RsFieldLookup, RsFunction, RsImplItem, RsInferType,
    RsLabel, RsLabelDecl, RsLambdaExpr, RsLetDecl, RsLetElseBranch, RsLetExpr, RsLifetime,
    RsLifetimeParameter, RsLitExpr, RsMacro2, RsMatchArmGuard, RsMetaItem, RsMethodCall,
    RsModDeclItem, RsModItem, RsNamedFieldDecl, RsOrPat, RsParenExpr, RsPat, RsPatBinding,
    RsPatBox, RsPatField, RsPatRange, RsPatRest, RsPatStruct, RsPatTup, RsPatTupleStruct, RsPath,
    RsPathExpr, RsPolybound, RsRangeExpr, RsRetExpr, RsStructItem, RsStructLiteralField,
    RsTildeConst, RsTraitItem, RsTraitRef, RsTraitType, RsTypeAlias, RsTypeArgumentList,
    RsTypeParameter, RsTypeQual, RsTypeReference, RsUnaryExpr, RsUseGroup, RsUseItem, RsUseSpeck,
    RsValueArgumentList, RsValueParameterList, RsVis, RsVisRestriction, RsYieldExpr,
};
use rover_syntax::literal::{RsLiteralKind, RsLiteralKindKind};
use rover_syntax::names_validator::RsNamesValidator;
use rover_syntax::ptr::{NodeKey, SyntaxNodePtr};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::fixes::add_async_attribute_fix::AddAsyncRecursionAttributeFix;
use crate::fixes::add_feature_attribute_fix::AddFeatureAttributeFix;
use crate::fixes::add_missing_supertrait_impl_fix::AddMissingSupertraitImplFix;
use crate::fixes::add_module_file_fix::AddModuleFileFix;
use crate::fixes::add_mutable_fix::AddMutableFix;
use crate::fixes::add_pat_rest_fix::AddPatRestFix;
use crate::fixes::add_self_fix::{AddSelfFix, SelfType};
use crate::fixes::add_struct_fields_pat_fix::AddStructFieldsPatFix;
use crate::fixes::add_tokio_main_fix::AddTokioMainFix;
use crate::fixes::add_turbofish_fix::AddTurbofishFix;
use crate::fixes::add_unsafe_fix::AddUnsafeFix;
use crate::fixes::change_function_signature_fix::ChangeFunctionSignatureFix;
use crate::fixes::convert_function_to_closure_fix::ConvertFunctionToClosureFix;
use crate::fixes::convert_to_sized_type_fix::{ConvertToBoxFix, ConvertToReferenceFix};
use crate::fixes::create_lifetime_parameter_from_usage_fix::CreateLifetimeParameterFromUsageFix;
use crate::fixes::enclose_expr_in_braces_fix::EncloseExprInBracesFix;
use crate::fixes::fill_function_arguments_fix::FillFunctionArgumentsFix;
use crate::fixes::fix_vis_restriction::FixVisRestriction;
use crate::fixes::make_async_fix::MakeAsyncFix;
use crate::fixes::make_public_fix::MakePublicFix;
use crate::fixes::name_suggestion_fix::NameSuggestionFix;
use crate::fixes::remove_attr_fix::RemoveAttrFix;
use crate::fixes::remove_element_fix::RemoveElementFix;
use crate::fixes::remove_redundant_function_arguments_fix::RemoveRedundantFunctionArgumentsFix;
use crate::fixes::remove_struct_literal_field_fix::RemoveStructLiteralFieldFix;
use crate::fixes::replace_box_syntax_fix::ReplaceBoxSyntaxFix;
use crate::fixes::replace_with_inclusive_range_fix::ReplaceWithInclusiveRangeFix;
use crate::fixes::replace_with_std_mem_drop_fix::ReplaceWithStdMemDropFix;
use crate::fixes::rs_convert_block_to_loop_fix::RsConvertBlockToLoopFix;
use crate::fixes::substitute_text_fix::SubstituteTextFix;
use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::{
    AnnotationBuilder, AnnotationHolder, HighlightSeverity, ProblemHighlightType,
    RsAnnotationHolder,
};

mod precise_capturing;

/// Reports the semantic errors of the `E0xxx` family and unstable features used without being
/// enabled: unresolved or private references, duplicate definitions, invalid labels and
/// lifetimes, wrong argument counts, misplaced items, invalid trait implementations and so on.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsErrorAnnotator;

impl RsErrorAnnotator {
    /// Whether highlighting an element also re-highlights its parents, IntelliJ's
    /// `HighlightRangeExtension.isForceHighlightParents`: true for Rust files.
    pub fn is_force_highlight_parents(&self, db: &RoverDb, file_id: FileId) -> bool {
        RsFile::from_file_id(db, file_id).is_some()
    }
}

impl AnnotatorBase for RsErrorAnnotator {
    const NAME: &'static str = "RsErrorAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        let SyntaxElement::Node(node) = element else {
            return;
        };
        let mut checker = Checker {
            db,
            holder: RsAnnotationHolder::new(holder),
            root: node.root(),
        };
        checker.visit(node);
    }
}

/// What the arity check of a call needs to know about the callee.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FunctionCallContext {
    pub expected_parameter_count: usize,
    pub function_type: FunctionType,
    pub function: Option<PsiNode<RsFunction>>,
}

pub trait RsErrorAnnotatorRsValueArgumentListExt {
    /// The context of the call or method call the arguments belong to.
    fn get_function_call_context(&self, db: &RoverDb) -> Option<FunctionCallContext>;
}

impl RsErrorAnnotatorRsValueArgumentListExt for PsiNode<RsValueArgumentList> {
    fn get_function_call_context(&self, db: &RoverDb) -> Option<FunctionCallContext> {
        let parent = self.parent(db)?;
        if let Some(call) = parent.cast::<RsCallExpr>() {
            RsErrorAnnotatorRsCallExprExt::get_function_call_context(&call, db)
        } else if let Some(call) = parent.cast::<RsMethodCall>() {
            RsErrorAnnotatorRsMethodCallExt::get_function_call_context(&call, db)
        } else {
            None
        }
    }
}

pub trait RsErrorAnnotatorRsCallExprExt {
    /// The context of a call of a function, closure or function pointer, by the adjusted type of
    /// the callee.
    fn get_function_call_context(&self, db: &RoverDb) -> Option<FunctionCallContext>;
}

impl RsErrorAnnotatorRsCallExprExt for PsiNode<RsCallExpr> {
    fn get_function_call_context(&self, db: &RoverDb) -> Option<FunctionCallContext> {
        let callee_type = self.expr(db)?.adjusted_type(db);
        match callee_type.kind() {
            TyKind::FunctionDef(function_def) => {
                let callable = &function_def.def;
                let count = callable.parameter_types(db).len();
                let self_count = usize::from(callable.self_parameter(db).is_some());
                let function_type = if callable.is_variadic(db) {
                    FunctionType::VariadicFunction
                } else {
                    FunctionType::Function
                };
                let function = match callable {
                    RsCallable::Function(function) => Some(function.clone()),
                    RsCallable::EnumVariant(_) | RsCallable::StructItem(_) => None,
                };
                Some(FunctionCallContext {
                    expected_parameter_count: count + self_count,
                    function_type,
                    function,
                })
            }
            TyKind::Closure(closure) => Some(FunctionCallContext {
                expected_parameter_count: closure.fn_sig.param_types.len(),
                function_type: FunctionType::Closure,
                function: None,
            }),
            TyKind::FunctionPointer(pointer) => Some(FunctionCallContext {
                expected_parameter_count: pointer.fn_sig.param_types.len(),
                function_type: FunctionType::Function,
                function: None,
            }),
            _ => None,
        }
    }
}

pub trait RsErrorAnnotatorRsMethodCallExt {
    /// The context of a call of the method the call resolves to.
    fn get_function_call_context(&self, db: &RoverDb) -> Option<FunctionCallContext>;
}

impl RsErrorAnnotatorRsMethodCallExt for PsiNode<RsMethodCall> {
    fn get_function_call_context(&self, db: &RoverDb) -> Option<FunctionCallContext> {
        let function = self
            .reference(db)?
            .resolve(db)?
            .cast::<PsiNode<RsFunction>>()?;
        let count = function
            .value_parameter_list(db)?
            .value_parameter_list(db)
            .len();
        let function_type = if function.is_variadic(db) {
            FunctionType::VariadicFunction
        } else {
            FunctionType::Function
        };
        Some(FunctionCallContext {
            expected_parameter_count: count,
            function_type,
            function: Some(function),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DuplicateInfo {
    namespace: Namespace,
    name: SmolStr,
    /// All elements in scope with this `name` and `namespace`.
    elements: Vec<AnyRsElement>,
}

type DuplicatesMap = FxHashMap<AnyRsElement, DuplicateInfo>;

/// The duplicates of the scopes of the file, by scope.
static DUPLICATES_BY_SCOPE: Key<Mutex<FxHashMap<NodeKey, Arc<DuplicatesMap>>>> =
    Key::new("org.rust.ide.annotator.RsErrorAnnotator.duplicates");

/// A quick fix created by this annotator, carried through [`RsDiagnostic`] as an
/// [`IdeFix`].
#[derive(Clone)]
struct SharedFix(Arc<dyn LocalQuickFix>);

impl LocalQuickFix for SharedFix {
    fn name(&self) -> String {
        self.0.name()
    }

    fn family_name(&self) -> String {
        self.0.family_name()
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        self.0.apply(ctx);
    }

    fn starts_in_write_action(&self) -> bool {
        self.0.starts_in_write_action()
    }

    fn available_in_batch_mode(&self) -> bool {
        self.0.available_in_batch_mode()
    }

    fn supports_macros(&self) -> bool {
        self.0.supports_macros()
    }
}

fn ide_fix(fix: impl LocalQuickFix + 'static) -> FixDescriptor {
    FixDescriptor::Ide(IdeFix(Arc::new(SharedFix(Arc::new(fix)))))
}

fn boxed(fix: impl LocalQuickFix + 'static) -> Box<dyn LocalQuickFix> {
    Box::new(fix)
}

fn psi_of<T: FromPsiNode>(node: &SyntaxNode) -> Option<T> {
    T::from_psi_node(PsiNode::new(RsNode::from(node.clone())))
}

fn node_element(node: &impl PsiElement, db: &RoverDb) -> SyntaxElement {
    SyntaxElement::Node(node.syntax(db))
}

fn element_key(element: &SyntaxElement) -> NodeKey {
    NodeKey::new(
        element.tree_id(),
        SyntaxNodePtr {
            raw_kind: element.kind(),
            range: element.text_range(),
        },
    )
}

fn token_key(token: &SyntaxToken) -> NodeKey {
    element_key(&SyntaxElement::Token(token.clone()))
}

fn has_kind(node: &PsiNode<RsNode>, kind: SyntaxKind) -> bool {
    node.kind() == kind
}

/// Whether `let_expr` is an operand of a `&&` chain forming an `if` or `while` condition.
fn is_let_chain_operand(let_expr: SyntaxNode) -> bool {
    let mut node = let_expr;
    while let Some(parent) = node.parent() {
        if parent.kind() == SyntaxKind::CONDITION.raw() {
            return true;
        }
        let is_and = RsBinaryExpr::cast(parent.clone())
            .and_then(|it| it.binary_op())
            .is_some_and(|op| op.andand().is_some());
        if !is_and {
            return false;
        }
        node = parent;
    }
    false
}

fn is_kind(element: Option<&PsiNode<RsNode>>, kind: SyntaxKind) -> bool {
    element.is_some_and(|it| it.kind() == kind)
}

/// The child token of `node` of the given kind, IntelliJ's `node.findChildByType`.
fn child_token(node: &SyntaxNode, kind: SyntaxKind) -> Option<SyntaxToken> {
    node.children_with_tokens()
        .filter_map(SyntaxElement::into_token)
        .find(|it| it.kind() == kind.raw())
}

fn is_comparison_binary_expr(db: &RoverDb, expr: Option<&PsiNode<RsExpr>>) -> bool {
    let Some(binary) = expr.and_then(|it| it.cast::<RsBinaryExpr>()) else {
        return false;
    };
    matches!(
        binary.operator_type(db),
        BinaryOperator::Bool(BoolOp::Comparison(_) | BoolOp::Equality(_))
    )
}

/// Whether the element is one of the `Fn` (`Fn`, `FnMut`, `FnOnce`) or `AsyncFn` (`AsyncFn`,
/// `AsyncFnMut`, `AsyncFnOnce`) traits.
fn is_fn_like_trait(db: &RoverDb, element: &impl RsElement) -> bool {
    let items = element.known_items(db);
    let key = element.node_key();
    items
        .fn_traits(db)
        .chain(items.async_fn_traits(db))
        .any(|it| it.node_key() == key)
}

fn is_valid_self_super_prefix(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
    let node = path.syntax_node(db);
    if node.self_().is_none() && node.super_().is_none() {
        return true;
    }
    if node.path().is_none() && node.coloncolon().is_some() {
        return false;
    }
    if node.self_().is_some()
        && node.path().is_some()
        && path.ancestor_strict::<PsiNode<RsUseGroup>>(db).is_none()
    {
        return false;
    }
    if node.super_().is_some() {
        let Some(qualifier) = node.path() else {
            return true;
        };
        return qualifier.self_().is_some() || qualifier.super_().is_some();
    }
    true
}

fn is_self_import(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
    path.syntax_node(db).self_().is_some()
        && path
            .parent(db)
            .and_then(|it| it.cast::<RsUseSpeck>())
            .is_some_and(|speck| speck.use_group(db).is_none())
}

fn is_use_speck_self_import(db: &RoverDb, speck: &PsiNode<RsUseSpeck>) -> bool {
    speck
        .path(db)
        .and_then(|path| path.reference_name(db))
        .as_deref()
        == Some("self")
        && speck.text(db) == "self"
}

/// The namespaces checked for duplicates of `element`: const and type parameters with the
/// same name are not allowed even though they live in different namespaces.
fn namespaces_for_duplicates_check(db: &RoverDb, element: &AnyRsNamedElement) -> Namespaces {
    match element {
        AnyRsNamedElement::ConstParameter(_) => TYPES_N_VALUES,
        AnyRsNamedElement::ExternCrateItem(_) => TYPES,
        _ => element.namespaces(db),
    }
}

/// The named elements among the children (or all descendants) of `node`, not entering
/// function pointer types.
fn named_children(node: &SyntaxNode, recursively: bool, result: &mut Vec<AnyRsNamedElement>) {
    if node.kind() == SyntaxKind::FN_POINTER_TYPE.raw() {
        return;
    }
    for child in node.children() {
        if let Some(named) = psi_of::<AnyRsNamedElement>(&child) {
            result.push(named);
        }
        if recursively {
            named_children(&child, true, result);
        }
    }
}

/// The name of a field declaration: its identifier, or its position for tuple fields.
fn field_name(db: &RoverDb, field: &AnyRsFieldDecl) -> Option<SmolStr> {
    match field {
        AnyRsFieldDecl::NamedFieldDecl(field) => field.name(db),
        AnyRsFieldDecl::TupleFieldDecl(field) => RsTupleFieldDeclExt::name(field, db),
    }
}

/// The `mod` declaration of the file, IntelliJ-Rust's `RsFile.declaration`.
fn file_declaration(db: &RoverDb, file: &PsiNode<RsFileNode>) -> Option<PsiNode<RsModDeclItem>> {
    let RsFileBase::File(original) = RsFile::new(file.clone()).original_file(db) else {
        return None;
    };
    if original.psi_node().is_crate_root(db) {
        return None;
    }
    RsModulesIndex::get_declarations_for(db, &original)
        .into_iter()
        .next()
}

/// An element that has a visibility, IntelliJ-Rust's `RsVisible`.
enum Visible {
    Item(AnyRsItemElement),
    Field(AnyRsFieldDecl),
    EnumVariant(PsiNode<RsEnumVariant>),
    Mod(AnyRsMod),
}

impl Visible {
    fn from_element(element: &AnyRsElement) -> Option<Visible> {
        if let Some(item) = element.cast::<AnyRsItemElement>() {
            return Some(Visible::Item(item));
        }
        if let Some(field) = element.cast::<AnyRsFieldDecl>() {
            return Some(Visible::Field(field));
        }
        if let Some(variant) = element.cast::<PsiNode<RsEnumVariant>>() {
            return Some(Visible::EnumVariant(variant));
        }
        element.cast::<AnyRsMod>().map(Visible::Mod)
    }

    fn psi(&self) -> PsiNode<RsNode> {
        match self {
            Visible::Item(it) => it.psi(),
            Visible::Field(it) => it.psi(),
            Visible::EnumVariant(it) => it.psi(),
            Visible::Mod(it) => it.psi(),
        }
    }

    fn is_visible_from(&self, db: &RoverDb, mod_: &AnyRsMod) -> bool {
        match self {
            Visible::Item(it) => it.is_visible_from(db, mod_),
            Visible::Field(it) => it.is_visible_from(db, mod_),
            Visible::EnumVariant(it) => it.is_visible_from(db, mod_),
            Visible::Mod(it) => it.is_visible_from(db, mod_),
        }
    }

    fn crate_root(&self, db: &RoverDb) -> Option<AnyRsMod> {
        match self {
            Visible::Item(it) => it.crate_root(db),
            Visible::Field(it) => it.crate_root(db),
            Visible::EnumVariant(it) => it.crate_root(db),
            Visible::Mod(it) => it.crate_root(db),
        }
    }

    /// The element whose visibility modifier controls the visibility: the element itself, or
    /// the declaration of a file module.
    fn visibility_owner(&self, db: &RoverDb) -> Option<PsiNode<RsNode>> {
        match self {
            Visible::Mod(AnyRsMod::File(file)) => file_declaration(db, file).map(|it| it.upcast()),
            _ => Some(self.psi()),
        }
    }
}

/// The attributes of a function seen as a possible attribute procedural macro owner.
struct FunctionAttributes<'a>(&'a PsiNode<RsFunction>);

impl RsAttributeOwnerPsiOrStub<PsiNode<RsMetaItem>> for FunctionAttributes<'_> {
    fn raw_meta_items(&self, db: &RoverDb) -> impl Iterator<Item = PsiNode<RsMetaItem>> {
        RsDocAndAttributeOwner::raw_meta_items(self.0, db).into_iter()
    }

    fn raw_outer_meta_items(&self, db: &RoverDb) -> impl Iterator<Item = PsiNode<RsMetaItem>> {
        RsDocAndAttributeOwner::raw_outer_meta_items(self.0, db).into_iter()
    }

    fn containing_crate(&self, db: &RoverDb) -> CrateRef {
        RsElementExt::containing_crate(self.0, db)
    }
}

impl RsAttrProcMacroOwnerPsiOrStub<PsiNode<RsMetaItem>> for FunctionAttributes<'_> {}

fn has_async_recursion_proc_macro(db: &RoverDb, function: &PsiNode<RsFunction>) -> bool {
    let stub = function.attribute_stub(db);
    let attribute_stub = stub
        .as_ref()
        .and_then(|stub| stub.payload::<RsStubPayload>())
        .and_then(RsStubPayload::as_attribute_owner);
    ProcMacroAttribute::get_proc_macro_attribute_without_resolve(
        db,
        &FunctionAttributes(function),
        attribute_stub,
        None,
        false,
        None,
        true,
    )
    .into_iter()
    .any(|attr| match attr {
        ProcMacroAttribute::Attr { attr, .. } => {
            attr.path(db)
                .and_then(|path| path.reference_name(db))
                .as_deref()
                == Some("async_recursion")
        }
        ProcMacroAttribute::Derive { .. } => false,
    })
}

fn is_builtin_with_name(db: &RoverDb, attr: &AnyRsAttr, target: &str) -> bool {
    let Some(name) = attr.meta_item(db).and_then(|it| it.name(db)) else {
        return false;
    };
    if name != target || !RS_BUILTIN_ATTRIBUTES.contains_key(&name) {
        return false;
    }
    match attr
        .find_in_scope(db, &name, MACROS)
        .and_then(|it| it.cast::<PsiNode<RsFunction>>())
    {
        Some(proc_macro) => !proc_macro.is_attribute_proc_macro_def(db),
        None => true,
    }
}

fn is_top_level(db: &RoverDb, pat: &PsiNode<RsPat>) -> bool {
    pat.descendant_of_type_strict::<PsiNode<RsPatBinding>>(db)
        .is_some_and(|binding| binding.top_level_pattern(db) == *pat)
}

fn has_repr_int_type(db: &RoverDb, owner: &PsiNode<RsEnumItem>) -> bool {
    owner
        .query_attributes(db)
        .repr_attributes(db)
        .into_iter()
        .filter_map(|it| it.meta_item_args(db))
        .flat_map(|it| it.meta_item_list(db))
        .filter_map(|it| it.name(db))
        .any(|name| TyInteger::NAMES.contains(&name.as_str()))
}

fn has_struct_or_tuple_enum_variant_with_discriminant(
    db: &RoverDb,
    enum_: &PsiNode<RsEnumItem>,
) -> bool {
    enum_.enum_body(db).is_some_and(|body| {
        body.enum_variant_list(db).iter().any(|variant| {
            (variant.block_fields(db).is_some() || variant.tuple_fields(db).is_some())
                && variant.syntax_node(db).variant_discriminant().is_some()
        })
    })
}

fn is_in_trait(db: &RoverDb, vis: &PsiNode<RsVis>) -> bool {
    vis.parent(db)
        .and_then(AnyRsAbstractable::from_psi_node)
        .is_some_and(|it| matches!(it.owner(db), RsAbstractableOwner::Trait(_)))
}

fn is_in_trait_impl(db: &RoverDb, vis: &PsiNode<RsVis>) -> bool {
    vis.parent(db)
        .and_then(AnyRsAbstractable::from_psi_node)
        .is_some_and(|it| it.owner(db).is_trait_impl())
}

fn is_in_enum_variant_field(db: &RoverDb, vis: &PsiNode<RsVis>) -> bool {
    let Some(field) = vis.parent(db) else {
        return false;
    };
    if !has_kind(&field, SyntaxKind::NAMED_FIELD_DECL)
        && !has_kind(&field, SyntaxKind::TUPLE_FIELD_DECL)
    {
        return false;
    }
    is_kind(
        field.parent(db).and_then(|it| it.parent(db)).as_ref(),
        SyntaxKind::ENUM_VARIANT,
    )
}

/// Whether the return type of a function inside a trait impl makes `impl Trait` feature gated
/// rather than forbidden.
fn is_feature_gated(db: &RoverDb, invalid_context: &PsiNode<RsNode>) -> bool {
    has_kind(invalid_context, SyntaxKind::RET_TYPE)
        && invalid_context
            .parent(db)
            .and_then(|parent| {
                parent
                    .ancestor_strict_with_stop_at::<AnyRsTraitOrImpl>(db, AnyRsAbstractable::KINDS)
            })
            .is_some_and(|it| it.implemented_trait(db).is_some())
}

fn can_be_reexported(
    db: &RoverDb,
    reexport_visibility: &RsVisibility,
    item: &AnyRsItemElement,
) -> bool {
    let item_visibility = item.visibility(db);
    if matches!(item_visibility, RsVisibility::Public) {
        return true;
    }
    match reexport_visibility {
        RsVisibility::Public => false,
        RsVisibility::Restricted(in_mod) => {
            let target_mod = match item_visibility {
                RsVisibility::Restricted(item_mod) => Some(item_mod),
                _ => item.containing_mod(db),
            };
            target_mod.is_some_and(|it| in_mod.super_mods(db).contains(&it))
        }
        RsVisibility::Private => {
            tracing::error!("a re-export cannot be private");
            true
        }
    }
}

fn returns_future(db: &RoverDb, function: &AnyRsFunctionOrLambda) -> bool {
    let lookup = function.impl_lookup(db);
    let Some(return_type) = function
        .ret_type(db)
        .and_then(|it| it.type_reference(db))
        .map(|it| it.norm_type(db))
    else {
        return false;
    };
    let Some(future_trait) = lookup.items().future(db) else {
        return false;
    };
    lookup.can_select(
        &TraitRef::new(return_type, BoundElement::new(future_trait)),
        0,
    )
}

struct Checker<'db, 'h> {
    db: &'db RoverDb,
    holder: RsAnnotationHolder<'h>,
    /// The root of the tree of the annotated element.
    root: SyntaxNode,
}

macro_rules! dispatch {
    ($self:ident, $node:ident, { $($kind:ident => $method:ident,)+ }) => {
        match SyntaxKind::from_raw($node.kind()) {
            $(
                Some(SyntaxKind::$kind) => {
                    if let Some(it) = psi_of($node) {
                        $self.$method(&it);
                    }
                }
            )+
            _ => {}
        }
    };
}

impl Checker<'_, '_> {
    fn visit(&mut self, node: &SyntaxNode) {
        dispatch!(self, node, {
            INFER_TYPE => check_infer_type,
            CONDITION => check_condition,
            CONSTANT => check_constant,
            TYPE_ARGUMENT_LIST => check_type_argument_list,
            VALUE_PARAMETER_LIST => check_value_parameter_list,
            VALUE_ARGUMENT_LIST => check_value_argument_list,
            STRUCT_ITEM => check_struct_item,
            ENUM_ITEM => check_enum_item,
            ENUM_VARIANT => check_enum_variant,
            EXTERN_ABI => check_extern_abi,
            FUNCTION => check_function,
            IMPL_ITEM => check_impl,
            LET_DECL => check_let_decl,
            LET_EXPR => check_let_expr,
            LET_ELSE_BRANCH => check_let_else_branch,
            LABEL => check_label,
            LABEL_DECL => check_label_decl,
            LAMBDA_EXPR => check_lambda_expr,
            LIFETIME => check_lifetime,
            MACRO_2 => check_macro2,
            MATCH_ARM_GUARD => check_match_arm_guard,
            MOD_DECL_ITEM => check_mod_decl,
            MOD_ITEM => check_mod_item,
            USE_SPECK => check_use_speck,
            PAT_BOX => check_pat_box,
            PAT_FIELD => check_pat_field,
            PAT_BINDING => check_pat_binding,
            PAT_REST => check_pat_rest,
            PAT_RANGE => check_pat_range,
            OR_PAT => check_or_pat,
            PATH => check_path,
            NAMED_FIELD_DECL => check_named_field_decl,
            RET_EXPR => check_ret_expr,
            TRAIT_ITEM => check_trait_item,
            TYPE_ALIAS => check_type_alias,
            TYPE_PARAMETER => check_type_parameter,
            CONST_PARAMETER => check_const_parameter,
            LIFETIME_PARAMETER => check_lifetime_parameter,
            VIS => check_vis,
            VIS_RESTRICTION => check_vis_restriction,
            UNARY_EXPR => check_unary,
            BINARY_EXPR => check_binary,
            EXTERN_CRATE_ITEM => check_extern_crate,
            DOT_EXPR => check_dot_expr,
            YIELD_EXPR => check_yield_expr,
            ARRAY_TYPE => check_array_type,
            ARRAY_EXPR => check_array_expr,
            VARIANT_DISCRIMINANT => collect_diagnostics,
            POLYBOUND => check_polybound,
            PRECISE_CAPTURING => check_precise_capturing,
            TILDE_CONST => check_tilde_const,
            TRAIT_REF => check_trait_ref,
            CALL_EXPR => check_call_expr,
            BLOCK_EXPR => check_block_expr,
            BREAK_EXPR => check_break_expr,
            CONT_EXPR => check_cont_expr,
            INNER_ATTR => check_attr,
            OUTER_ATTR => check_attr,
            RANGE_EXPR => check_range_expr,
            TRAIT_TYPE => check_trait_type,
            SELF_PARAMETER => check_param_attrs,
            VALUE_PARAMETER => check_param_attrs,
            VARIADIC => check_param_attrs,
            PAT_STRUCT => check_rs_pat_struct,
            PAT_TUPLE_STRUCT => check_rs_pat_tuple_struct,
            PAT_TUP => check_rs_pat_tup,
            STRUCT_LITERAL_FIELD => check_struct_literal_field,
            FIELD_LOOKUP => check_field_lookup,
            DEFAULT_PARAMETER_VALUE => collect_diagnostics,
            LIT_EXPR => check_lit_expr,
        });
    }

    // Annotations

    /// The range of the file corresponding to `range`, a range of the tree of `anchor`.
    fn map_range(&self, anchor: &PsiNode<RsNode>, range: TextRange) -> Option<TextRange> {
        let session = self.holder.current_annotation_session();
        if session.is_in_annotated_tree(anchor) {
            return Some(range);
        }
        let range_in_anchor = range.checked_sub(anchor.text_range().start())?;
        let (source, mapped) = session.expansion_mapper.as_ref()?.map_to_macro_call(
            self.db,
            anchor,
            range_in_anchor,
        )?;
        session
            .is_in_annotated_tree(&source)
            .then(|| mapped + source.text_range().start())
    }

    /// Starts an annotation of `range`, which starts at `element`, unless `element` does not
    /// exist after macro expansion or has no counterpart in the file.
    fn annotate(
        &mut self,
        element: &SyntaxElement,
        range: TextRange,
        severity: HighlightSeverity,
        message: Option<String>,
        fixes: Vec<Box<dyn LocalQuickFix>>,
    ) -> Option<AnnotationBuilder<'_>> {
        let anchor = match element {
            SyntaxElement::Node(node) => node.clone(),
            SyntaxElement::Token(token) => token.parent()?,
        };
        let anchor = PsiNode::new(RsNode::from(anchor));
        let range = self.map_range(&anchor, range)?;
        let builder = self
            .holder
            .new_annotation(self.db, &anchor, severity, message, fixes)?;
        Some(builder.range(range))
    }

    fn create_error_annotation(
        &mut self,
        element: &SyntaxElement,
        message: String,
        fixes: Vec<Box<dyn LocalQuickFix>>,
    ) {
        let range = element.text_range();
        if let Some(builder) = self.annotate(
            element,
            range,
            HighlightSeverity::Error,
            Some(message),
            fixes,
        ) {
            builder.create();
        }
    }

    /// The node or token of the annotated tree `key` identifies.
    fn resolve(&self, key: NodeKey) -> Option<SyntaxElement> {
        let root = &self.root;
        if root.tree_id() != key.tree_id || !root.text_range().contains_range(key.ptr.range) {
            return None;
        }
        let mut element = root.covering_element(key.ptr.range);
        loop {
            if element.kind() == key.ptr.raw_kind && element.text_range() == key.ptr.range {
                return Some(element);
            }
            element = SyntaxElement::Node(element.parent()?);
        }
    }

    fn add_opt(&mut self, diagnostic: Option<RsDiagnostic>) {
        if let Some(diagnostic) = diagnostic {
            self.add(diagnostic);
        }
    }

    /// IntelliJ-Rust's `RsDiagnostic.addToHolder`.
    fn add(&mut self, diagnostic: RsDiagnostic) {
        let Some(element) = self.resolve(diagnostic.element) else {
            return;
        };
        let prepared = diagnostic.prepare(self.db);
        let text_range = diagnostic.text_range();
        let is_ranged = |it: &&QuickFixWithRange| {
            it.availability_range
                .is_some_and(|range| range != text_range)
        };
        let mut fixes: Vec<Box<dyn LocalQuickFix>> = prepared
            .fixes
            .iter()
            .filter(|it| !is_ranged(it))
            .filter_map(|it| self.quick_fix(&it.fix))
            .collect();
        fixes.extend(self.code_fixes(&diagnostic, &element));
        let ranged_fixes: Vec<(TextRange, Box<dyn LocalQuickFix>)> = prepared
            .fixes
            .iter()
            .filter(is_ranged)
            .filter_map(|it| Some((it.availability_range?, self.quick_fix(&it.fix)?)))
            .collect();
        let (severity, highlight_type) = match prepared.severity {
            Severity::Info => (
                HighlightSeverity::Information,
                ProblemHighlightType::Information,
            ),
            Severity::Warn => (HighlightSeverity::Warning, ProblemHighlightType::Warning),
            Severity::Error => (HighlightSeverity::Error, ProblemHighlightType::GenericError),
            Severity::UnknownSymbol => (
                HighlightSeverity::Error,
                ProblemHighlightType::LikeUnknownSymbol,
            ),
        };
        let message = prepared.message();
        let tooltip = prepared.full_description();
        let Some(builder) = self.annotate(&element, text_range, severity, Some(message), fixes)
        else {
            return;
        };
        let mut builder = builder.tooltip(tooltip).highlight_type(highlight_type);
        if let Some(error_code) = prepared.error_code {
            builder = builder.error_code(error_code.code());
        }
        if let Some(text_attributes) = prepared.text_attributes {
            builder = builder.text_attributes(text_attributes);
        }
        builder.create();

        // A fix available in a range of its own is offered there instead of in the range of the
        // annotation, so it gets an annotation without a message of its own.
        let mut by_range: Vec<(TextRange, Vec<Box<dyn LocalQuickFix>>)> = Vec::new();
        for (range, fix) in ranged_fixes {
            match by_range.iter_mut().find(|(it, _)| *it == range) {
                Some((_, fixes)) => fixes.push(fix),
                None => by_range.push((range, vec![fix])),
            }
        }
        for (range, fixes) in by_range {
            let Some(builder) =
                self.annotate(&element, range, HighlightSeverity::Information, None, fixes)
            else {
                continue;
            };
            builder
                .highlight_type(ProblemHighlightType::Information)
                .create();
        }
    }

    /// The quick fix `fix` describes.
    fn quick_fix(&self, fix: &FixDescriptor) -> Option<Box<dyn LocalQuickFix>> {
        let db = self.db;
        match fix {
            FixDescriptor::AddFeatureAttribute {
                feature_name,
                element,
            } => Some(boxed(AddFeatureAttributeFix::new(
                feature_name.to_string(),
                self.resolve(*element)?,
            ))),
            FixDescriptor::RemoveStructLiteralField {
                field,
                removing_field_name,
            } => Some(boxed(RemoveStructLiteralFieldFix::new(
                field.clone(),
                removing_field_name.clone(),
            ))),
            FixDescriptor::RemoveElement {
                element,
                removing_element_name,
            } => Some(boxed(RemoveElementFix::new(
                self.resolve(*element)?,
                removing_element_name.clone(),
            ))),
            FixDescriptor::MakePublic {
                element,
                element_name,
                within_one_crate,
            } => MakePublicFix::create_if_compatible(
                db,
                element,
                element_name.as_deref(),
                *within_one_crate,
            )
            .map(boxed),
            FixDescriptor::AddMutable { binding } => Some(boxed(AddMutableFix::new(
                db,
                AnyRsNamedElement::from_psi_node(binding.clone())?,
            ))),
            FixDescriptor::ConvertBlockToLoop { element } => {
                Some(boxed(RsConvertBlockToLoopFix::new(element.clone())))
            }
            FixDescriptor::Ide(IdeFix(fix)) => {
                fix.downcast_ref::<SharedFix>().map(|it| boxed(it.clone()))
            }
        }
    }

    /// The fixes of the diagnostics reported by this annotator that are computed from the code.
    fn code_fixes(
        &self,
        diagnostic: &RsDiagnostic,
        element: &SyntaxElement,
    ) -> Vec<Box<dyn LocalQuickFix>> {
        let db = self.db;
        let element_psi = || match element {
            SyntaxElement::Node(node) => Some(PsiNode::new(RsNode::from(node.clone()))),
            SyntaxElement::Token(_) => None,
        };
        match &diagnostic.kind {
            RsDiagnosticKind::SelfInStaticMethodError { function } => {
                if function.owner(db).is_impl_or_trait() {
                    vec![boxed(AddSelfFix::new(
                        db,
                        function.clone(),
                        SelfType::default(),
                    ))]
                } else {
                    Vec::new()
                }
            }
            RsDiagnosticKind::TraitMissingUnsafeImplError { .. } => element_psi()
                .and_then(|it| AddUnsafeFix::create(db, &it))
                .map(boxed)
                .into_iter()
                .collect(),
            RsDiagnosticKind::IncorrectlyPlacedInlineAttr { attr }
            | RsDiagnosticKind::DeriveAttrUnsupportedItem { element: attr } => {
                AnyRsAttr::from_psi_node(attr.clone())
                    .map(|attr| boxed(RemoveAttrFix::new(db, &attr)))
                    .into_iter()
                    .collect()
            }
            RsDiagnosticKind::ExplicitCallToDrop => {
                let call = match element {
                    SyntaxElement::Node(node) => node.parent(),
                    SyntaxElement::Token(token) => token.parent(),
                };
                call.map(|it| {
                    boxed(ReplaceWithStdMemDropFix::new(PsiNode::new(RsNode::from(
                        it,
                    ))))
                })
                .into_iter()
                .collect()
            }
            RsDiagnosticKind::UndeclaredLifetimeError { lifetime } => {
                CreateLifetimeParameterFromUsageFix::try_create(db, lifetime)
                    .map(boxed)
                    .into_iter()
                    .collect()
            }
            RsDiagnosticKind::SizedTraitIsNotImplemented { element, .. } => vec![
                boxed(ConvertToReferenceFix::new(element.upcast())),
                boxed(ConvertToBoxFix::new(element.upcast())),
            ],
            RsDiagnosticKind::IncorrectVisibilityRestriction { vis_restriction } => {
                vec![boxed(FixVisRestriction::new(vis_restriction.clone()))]
            }
            RsDiagnosticKind::ModuleNotFound { mod_decl } => {
                AddModuleFileFix::create_fixes(db, mod_decl, false)
                    .into_iter()
                    .map(boxed)
                    .collect()
            }
            RsDiagnosticKind::MissingFieldsInTuplePattern { pat, .. }
            | RsDiagnosticKind::MissingFieldsInStructPattern { pat, .. } => vec![
                boxed(AddStructFieldsPatFix::new(pat.upcast())),
                boxed(AddPatRestFix::new(pat.upcast())),
            ],
            RsDiagnosticKind::InvalidReexport { exported_item, .. } => {
                let name = exported_item
                    .cast::<AnyRsNamedElement>()
                    .and_then(|it| it.name(db));
                MakePublicFix::create_if_compatible(
                    db,
                    &exported_item.psi(),
                    name.as_deref(),
                    false,
                )
                .map(boxed)
                .into_iter()
                .collect()
            }
            RsDiagnosticKind::InvalidAbi { element, abi_name } => {
                let Some(expr) = element.cast::<RsExpr>() else {
                    return Vec::new();
                };
                let valid_names: Vec<String> = SUPPORTED_CALLING_CONVENTIONS
                    .keys()
                    .map(|it| (*it).to_owned())
                    .collect();
                NameSuggestionFix::create_applicable(
                    &expr,
                    abi_name,
                    &valid_names,
                    2,
                    Arc::new(|name: &str| {
                        RsPsiFactory::new().create_expression(&format!("\"{name}\""))
                    }),
                )
                .into_iter()
                .map(boxed)
                .collect()
            }
            RsDiagnosticKind::InvalidConstGenericArgument { expr } => {
                vec![boxed(EncloseExprInBracesFix::new(expr.clone()))]
            }
            _ => Vec::new(),
        }
    }

    // Compiler features

    fn check_feature(&mut self, feature: &CompilerFeature, element: SyntaxElement, name: &str) {
        self.check_feature_with_fixes(feature, element, name, Vec::new(), Vec::new());
    }

    fn check_feature_with_fixes(
        &mut self,
        feature: &CompilerFeature,
        element: SyntaxElement,
        name: &str,
        experimental_fixes: Vec<FixDescriptor>,
        removed_fixes: Vec<FixDescriptor>,
    ) {
        let diagnostic = feature.check(self.db, &element, name, experimental_fixes, removed_fixes);
        self.add_opt(diagnostic);
    }

    /// `CompilerFeature.check(holder, startElement, endElement, experimentalMessage, ...)`
    /// with the default message for removed features.
    fn check_feature_range(
        &mut self,
        feature: &CompilerFeature,
        start: SyntaxElement,
        end: Option<SyntaxElement>,
        message: String,
        experimental_fixes: Vec<FixDescriptor>,
    ) {
        let removed_message =
            RsBundle::message("inspection.message.has.been.removed", &[&feature.name]);
        let diagnostic = feature.check_with_end_element(
            self.db,
            &start,
            end.as_ref(),
            message,
            removed_message,
            experimental_fixes,
            Vec::new(),
        );
        self.add_opt(diagnostic);
    }

    // Checks

    fn check_macro2(&mut self, macro_: &PsiNode<RsMacro2>) {
        let Some(macro_kw) = macro_.syntax_node(self.db).macro_kw() else {
            return;
        };
        self.check_feature(
            CompilerFeature::decl_macro(),
            SyntaxElement::Token(macro_kw),
            &RsBundle::message("macro", &[]),
        );
    }

    fn check_rs_pat_tup(&mut self, pattern: &PsiNode<RsPatTup>) {
        let Some(pat) = pattern.cast::<RsPat>() else {
            return;
        };
        if is_top_level(self.db, &pat) {
            self.check_repeated_pat_identifiers(&pat.syntax(self.db));
        }
    }

    fn check_or_pat(&mut self, or_pat: &PsiNode<RsOrPat>) {
        let db = self.db;
        let parent = or_pat.context(db);
        let parent_parent = parent.as_ref().and_then(|it| it.context(db));
        let in_match_arm = is_kind(parent.as_ref(), SyntaxKind::MATCH_ARM);
        let in_condition = is_kind(parent.as_ref(), SyntaxKind::LET_EXPR)
            && is_kind(parent_parent.as_ref(), SyntaxKind::CONDITION);
        if !in_match_arm && !in_condition {
            self.check_feature(
                CompilerFeature::or_patterns(),
                node_element(or_pat, db),
                &RsBundle::message("or.patterns.syntax", &[]),
            );
        }

        let Some(pat) = or_pat.cast::<RsPat>() else {
            return;
        };
        if is_top_level(db, &pat) {
            for pat in or_pat.syntax_node(db).pat_list() {
                self.check_repeated_pat_identifiers(pat.syntax());
            }
        }
    }

    fn check_use_speck(&mut self, use_speck: &PsiNode<RsUseSpeck>) {
        let db = self.db;
        if use_speck.is_star_import(db) || use_speck.use_group(db).is_some() {
            return;
        }
        self.check_duplicate_import(use_speck);
        self.check_reexports(use_speck);
    }

    fn check_duplicate_import(&mut self, use_speck: &PsiNode<RsUseSpeck>) {
        let db = self.db;
        if self.check_duplicate_self_in_use_group(use_speck) {
            return;
        }
        let Some(scope) = use_speck
            .context_strict::<PsiNode<RsUseItem>>(db)
            .and_then(|it| it.context(db))
        else {
            return;
        };
        let duplicates_map = self.duplicates_by_namespace(&scope, false);
        let Some(info) = duplicates_map.get(&AnyRsElement::from(use_speck.clone())) else {
            return;
        };
        let Some(identifier) = use_speck.syntax(db).last_token() else {
            return;
        };
        let speck_key = use_speck.node_key();
        let other_duplicates = info.elements.iter().filter(|it| it.node_key() != speck_key);
        let error_code = if other_duplicates
            .clone()
            .any(|it| it.kind() == SyntaxKind::USE_SPECK)
        {
            RsErrorCode::E0252
        } else if other_duplicates
            .clone()
            .any(|it| it.kind() == SyntaxKind::EXTERN_CRATE_ITEM)
        {
            RsErrorCode::E0254
        } else {
            RsErrorCode::E0255
        };
        self.add(RsDiagnostic::duplicate_definition_error(
            token_key(&identifier),
            info.namespace,
            info.name.clone(),
            &scope,
            error_code,
        ));
    }

    fn check_duplicate_self_in_use_group(&mut self, use_speck: &PsiNode<RsUseSpeck>) -> bool {
        let db = self.db;
        if !is_use_speck_self_import(db, use_speck) {
            return false;
        }
        let Some(use_group) = use_speck.parent(db).and_then(|it| it.cast::<RsUseGroup>()) else {
            return false;
        };
        let self_imports: Vec<_> = use_group
            .use_speck_list(db)
            .into_iter()
            .filter(|it| is_use_speck_self_import(db, it))
            .collect();
        if self_imports.len() >= 2 && self_imports.contains(use_speck) {
            self.add(RsDiagnostic::new(
                use_speck.node_key(),
                RsDiagnosticKind::DuplicateSelfInUseGroup,
            ));
            true
        } else {
            false
        }
    }

    fn check_reexports(&mut self, use_speck: &PsiNode<RsUseSpeck>) {
        let db = self.db;
        let Some(item) = use_speck.ancestor_strict::<PsiNode<RsUseItem>>(db) else {
            return;
        };
        if !item.is_reexport(db) {
            return;
        }
        let Some(path) = use_speck.path(db) else {
            return;
        };
        let targets: Vec<AnyRsItemElement> = path
            .reference(db)
            .map(|it| it.multi_resolve(db))
            .unwrap_or_default()
            .iter()
            .filter_map(|it| it.cast::<AnyRsItemElement>())
            .collect();

        // Targets not accessible from the use element are reported by E0603
        let containing_mod = use_speck.containing_mod(db);
        let item_visibility = item.visibility(db);
        let invalid_targets: Vec<&AnyRsItemElement> = targets
            .iter()
            .filter(|it| {
                containing_mod
                    .as_ref()
                    .is_some_and(|mod_| it.is_visible_from(db, mod_))
            })
            .filter(|it| !can_be_reexported(db, &item_visibility, it))
            .collect();

        // The re-export is allowed if at least one item can be re-exported or nothing is invalid
        if invalid_targets.len() < targets.len() || invalid_targets.is_empty() {
            return;
        }

        let invalid_target = invalid_targets[0].clone();
        let reference_name = path.reference_name(db);
        let context = use_speck.context(db);
        let name = if reference_name.as_deref() == Some("self")
            && is_kind(context.as_ref(), SyntaxKind::USE_GROUP)
        {
            context
                .and_then(|it| it.context(db))
                .and_then(|it| it.cast::<RsUseSpeck>())
                .and_then(|it| it.path(db))
                .and_then(|it| it.reference_name(db))
                .or(reference_name)
        } else {
            reference_name
        };
        let Some(name) = name else {
            return;
        };
        let Some(element) = path.reference_name_element(db) else {
            return;
        };
        self.add(RsDiagnostic::new(
            token_key(&element),
            RsDiagnosticKind::InvalidReexport {
                name,
                exported_item: invalid_target,
            },
        ));
    }

    fn check_rs_pat_struct(&mut self, pat_struct: &PsiNode<RsPatStruct>) {
        let db = self.db;
        let Some(declaration) = pat_struct
            .syntax_node(db)
            .path()
            .map(PsiNode::new)
            .and_then(|path| path.reference(db))
            .and_then(|it| it.deep_resolve(db))
            .and_then(|it| it.cast::<AnyRsFieldsOwner>())
        else {
            return;
        };
        let Some(pat) = pat_struct.cast::<RsPat>() else {
            return;
        };
        let declaration_fields = declaration.fields(db);
        let declaration_field_names: Vec<Option<SmolStr>> = declaration_fields
            .iter()
            .map(|it| field_name(db, it))
            .collect();
        let body_fields: Vec<PsiNode<RsPatField>> = pat_struct
            .syntax_node(db)
            .pat_field_list()
            .map(PsiNode::new)
            .collect();
        let extra_fields: Vec<&PsiNode<RsPatField>> = body_fields
            .iter()
            .filter(|it| {
                let name = it.pat_field_kind(db).field_name(db);
                !declaration_field_names.contains(&Some(name))
            })
            .collect();

        let is_union = matches!(
            &declaration,
            AnyRsFieldsOwner::StructItem(item) if item.struct_kind(db) == RsStructKind::Union
        );
        if is_union {
            for field in extra_fields {
                self.add(RsDiagnostic::new(
                    field.node_key(),
                    RsDiagnosticKind::ExtraFieldInStructPattern {
                        extra_field: field.clone(),
                        kind_name: SmolStr::new_static("union"),
                    },
                ));
            }
            if body_fields.is_empty() {
                self.add(RsDiagnostic::new(
                    pat.node_key(),
                    RsDiagnosticKind::MissingFieldsInUnionPattern { pat: pat.clone() },
                ));
            } else if body_fields.len() > 1 {
                self.add(RsDiagnostic::new(
                    pat.node_key(),
                    RsDiagnosticKind::TooManyFieldsInUnionPattern { pat: pat.clone() },
                ));
            }
        } else {
            for field in extra_fields {
                self.add(RsDiagnostic::new(
                    field.node_key(),
                    RsDiagnosticKind::ExtraFieldInStructPattern {
                        extra_field: field.clone(),
                        kind_name: SmolStr::new_static("struct"),
                    },
                ));
            }

            let body_field_names: Vec<SmolStr> = body_fields
                .iter()
                .map(|it| it.pat_field_kind(db).field_name(db))
                .collect();
            let missing_fields: Vec<PsiNode<RsNode>> = declaration_fields
                .iter()
                .filter(|it| {
                    field_name(db, it).is_none_or(|name| !body_field_names.contains(&name))
                })
                .map(|it| it.psi())
                .collect();
            if !missing_fields.is_empty() && pat_struct.syntax_node(db).pat_rest().is_none() {
                self.add(RsDiagnostic::new(
                    pat.node_key(),
                    RsDiagnosticKind::MissingFieldsInStructPattern {
                        pat: pat.clone(),
                        declaration: declaration.psi(),
                        missing_fields,
                    },
                ));
            }

            self.check_repeated_pat_struct_fields(&body_fields);
        }

        if is_top_level(db, &pat) {
            self.check_repeated_pat_identifiers(&pat.syntax(db));
        }
    }

    fn check_repeated_pat_struct_fields(&mut self, pats: &[PsiNode<RsPatField>]) {
        let db = self.db;
        let mut visited_fields = FxHashSet::default();
        for pat in pats {
            let node = pat.syntax_node(db);
            let name = if let Some(binding) = node.pat_binding() {
                match binding.identifier() {
                    Some(identifier) => SmolStr::new(identifier.text()),
                    None => SmolStr::default(),
                }
            } else if let Some(field_full) = node.pat_field_full() {
                let Some(identifier) = field_full.identifier() else {
                    continue;
                };
                SmolStr::new(identifier.text())
            } else {
                continue;
            };

            if visited_fields.contains(&name) {
                self.add(RsDiagnostic::new(
                    pat.node_key(),
                    RsDiagnosticKind::RepeatedFieldInStructPattern {
                        repeated_field: pat.clone(),
                        name,
                    },
                ));
            } else {
                visited_fields.insert(name);
            }
        }
    }

    fn check_repeated_pat_identifiers(&mut self, top_pattern: &SyntaxNode) {
        self.collect_pat_identifiers(top_pattern, FxHashSet::default());
    }

    /// Reports the bindings of `pattern` repeating `identifiers` or each other and returns the
    /// identifiers bound so far.
    fn collect_pat_identifiers(
        &mut self,
        pattern: &SyntaxNode,
        mut identifiers: FxHashSet<SmolStr>,
    ) -> FxHashSet<SmolStr> {
        self.visit_pat_identifiers(pattern, &mut identifiers);
        identifiers
    }

    fn visit_pat_identifiers(&mut self, node: &SyntaxNode, visited: &mut FxHashSet<SmolStr>) {
        let db = self.db;
        if let Some(binding) = psi_of::<PsiNode<RsPatBinding>>(node) {
            let resolved = binding.reference(db).and_then(|it| it.resolve(db));
            if resolved
                .as_ref()
                .is_none_or(|it| it.kind() == SyntaxKind::NAMED_FIELD_DECL)
            {
                let name = binding
                    .syntax_node(db)
                    .identifier()
                    .map(|it| SmolStr::new(it.text()))
                    .unwrap_or_default();
                if visited.contains(&name) {
                    self.add(RsDiagnostic::new(
                        binding.node_key(),
                        RsDiagnosticKind::RepeatedIdentifierInPattern {
                            repeated_identifier: binding.clone(),
                            name,
                        },
                    ));
                } else {
                    visited.insert(name);
                }
            }
        } else if let Some(or_pat) = RsOrPat::cast(node.clone()) {
            // Assumes that all the branches bind the same identifiers
            let mut visited_in_branches = FxHashSet::default();
            for pat in or_pat.pat_list() {
                visited_in_branches
                    .extend(self.collect_pat_identifiers(pat.syntax(), visited.clone()));
            }
            visited.extend(visited_in_branches);
        } else {
            for child in node.children() {
                self.visit_pat_identifiers(&child, visited);
            }
        }
    }

    fn check_rs_pat_tuple_struct(&mut self, pat_tuple_struct: &PsiNode<RsPatTupleStruct>) {
        let db = self.db;
        let node = pat_tuple_struct.syntax_node(db);
        let Some(declaration) = node
            .path()
            .map(PsiNode::new)
            .and_then(|path| path.reference(db))
            .and_then(|it| it.deep_resolve(db))
            .and_then(|it| it.cast::<AnyRsFieldsOwner>())
        else {
            return;
        };
        let Some(pat) = pat_tuple_struct.cast::<RsPat>() else {
            return;
        };

        let declaration_fields_amount = declaration.fields(db).len();
        // Rest is non-binding, meaning it is accepted even if all fields are already bound
        let body_fields_amount = node
            .pat_list()
            .filter(|it| !matches!(it, RsPat::PatRest(_)))
            .count();
        if body_fields_amount < declaration_fields_amount && pat_tuple_struct.pat_rest(db).is_none()
        {
            self.add(RsDiagnostic::new(
                pat.node_key(),
                RsDiagnosticKind::MissingFieldsInTuplePattern {
                    pat: pat.clone(),
                    declaration: declaration.psi(),
                    expected_amount: declaration_fields_amount,
                    actual_amount: body_fields_amount,
                },
            ));
        } else if body_fields_amount > declaration_fields_amount {
            self.add(RsDiagnostic::new(
                pat.node_key(),
                RsDiagnosticKind::ExtraFieldInTupleStructPattern {
                    pat_tuple_struct: pat_tuple_struct.clone(),
                    extra_fields_amount: body_fields_amount,
                    expected_amount: declaration_fields_amount,
                },
            ));
        }

        if is_top_level(db, &pat) {
            self.check_repeated_pat_identifiers(&pat.syntax(db));
        }
    }

    fn check_trait_type(&mut self, trait_type: &PsiNode<RsTraitType>) {
        let db = self.db;
        self.check_trait_object_bounds(trait_type);

        if !trait_type.is_impl(db) {
            return;
        }

        let invalid_context = trait_type
            .ancestors(db)
            .take_while(|it| {
                !(has_kind(it, SyntaxKind::ASSOC_TYPE_BINDING)
                    && it.ancestor_strict::<PsiNode<RsTypeQual>>(db).is_none())
            })
            .find(|it| {
                let parent = it.parent(db);
                (!has_kind(it, SyntaxKind::TYPE_ARGUMENT_LIST)
                    && is_kind(parent.as_ref(), SyntaxKind::PATH))
                    || (!has_kind(it, SyntaxKind::MEMBERS)
                        && is_kind(parent.as_ref(), SyntaxKind::IMPL_ITEM))
                    || has_kind(it, SyntaxKind::FN_POINTER_TYPE)
                    || has_kind(it, SyntaxKind::WHERE_CLAUSE)
                    || has_kind(it, SyntaxKind::TYPE_PARAMETER_LIST)
                    || AnyRsFieldsOwner::can_cast(it.raw_kind())
                    || has_kind(it, SyntaxKind::FOREIGN_MOD_ITEM)
                    || is_feature_gated(db, it)
                // Type aliases and let expressions are not included because they are planned
                // to be allowed soon
            });

        if let Some(invalid_context) = invalid_context {
            if has_kind(&invalid_context, SyntaxKind::TYPE_QUAL) {
                self.add(RsDiagnostic::new(
                    trait_type.node_key(),
                    RsDiagnosticKind::ImplTraitNotAllowedInPathParams {
                        trait_type: trait_type.clone(),
                    },
                ));
            } else if is_feature_gated(db, &invalid_context) {
                let feature = CompilerFeature::return_position_impl_trait_in_trait();
                let fixes = match feature.availability(db, trait_type) {
                    FeatureAvailability::NotAvailable => Some(Vec::new()),
                    FeatureAvailability::CanBeAdded => {
                        Some(vec![feature.add_feature_fix(trait_type.node_key())])
                    }
                    _ => None,
                };
                if let Some(fixes) = fixes {
                    self.add(RsDiagnostic::new(
                        trait_type.node_key(),
                        RsDiagnosticKind::ImplTraitNotAllowedHere {
                            trait_type: trait_type.clone(),
                            fixes,
                        },
                    ));
                }
            } else {
                self.add(RsDiagnostic::new(
                    trait_type.node_key(),
                    RsDiagnosticKind::ImplTraitNotAllowedHere {
                        trait_type: trait_type.clone(),
                        fixes: Vec::new(),
                    },
                ));
            }
        }

        let outer_impl_or_stop = trait_type.ancestors(db).skip(1).find(|it| {
            it.cast::<RsTraitType>().is_some_and(|it| it.is_impl(db))
                || has_kind(it, SyntaxKind::ASSOC_TYPE_BINDING)
                || RsExpr::can_cast(it.raw_kind())
        });
        if is_kind(outer_impl_or_stop.as_ref(), SyntaxKind::TRAIT_TYPE) {
            self.add(RsDiagnostic::new(
                trait_type.node_key(),
                RsDiagnosticKind::NestedImplTraitNotAllowed {
                    trait_type: trait_type.clone(),
                },
            ));
        }
    }

    fn check_trait_object_bounds(&mut self, trait_type: &PsiNode<RsTraitType>) {
        let db = self.db;
        if trait_type.is_impl(db) {
            return;
        }
        let regular_traits: Vec<PsiNode<RsPolybound>> = trait_type
            .polybound_list(db)
            .into_iter()
            .filter(|it| {
                it.bound(db)
                    .and_then(|bound| bound.trait_ref(db))
                    .and_then(|trait_ref| trait_ref.resolve_to_trait(db))
                    .is_some_and(|trait_| !trait_.is_auto(db))
            })
            .collect();

        if regular_traits.len() > 1 {
            self.add(RsDiagnostic::new(
                regular_traits[1].node_key(),
                RsDiagnosticKind::OnlyAutoTraitsInTraitObjectError,
            ));
        }
    }

    fn check_struct_item(&mut self, item: &PsiNode<RsStructItem>) {
        self.check_duplicates_in_context(item);
    }

    fn check_mod_item(&mut self, item: &PsiNode<RsModItem>) {
        self.check_duplicates_in_context(item);
    }

    fn check_named_field_decl(&mut self, field: &PsiNode<RsNamedFieldDecl>) {
        self.check_duplicates_in_context(field);
    }

    fn check_trait_item(&mut self, item: &PsiNode<RsTraitItem>) {
        self.check_duplicates_in_context(item);
    }

    fn check_type_parameter(&mut self, parameter: &PsiNode<RsTypeParameter>) {
        self.check_duplicates_in_context(parameter);
    }

    fn check_enum_item(&mut self, item: &PsiNode<RsEnumItem>) {
        let db = self.db;
        self.check_duplicates_in_context(item);
        if let Some(body) = item.enum_body(db) {
            self.check_duplicate_enum_variants(&body);
        }
        if !has_repr_int_type(db, item)
            && has_struct_or_tuple_enum_variant_with_discriminant(db, item)
        {
            let node = item.syntax_node(db);
            let element = node
                .identifier()
                .or_else(|| node.enum_())
                .map_or_else(|| item.node_key(), |it| token_key(&it));
            self.add(RsDiagnostic::new(
                element,
                RsDiagnosticKind::ReprIntRequired,
            ));
        }
    }

    fn check_enum_variant(&mut self, variant: &PsiNode<RsEnumVariant>) {
        let db = self.db;
        self.check_duplicates_in_context(variant);
        let Some(discr) = variant.syntax_node(db).variant_discriminant() else {
            return;
        };
        if variant.block_fields(db).is_some() || variant.tuple_fields(db).is_some() {
            let element = match discr.expr() {
                Some(expr) => SyntaxElement::Node(expr.syntax().clone()),
                None => SyntaxElement::Node(discr.syntax().clone()),
            };
            self.check_feature(
                CompilerFeature::arbitrary_enum_discriminant(),
                element,
                &RsBundle::message("discriminant.on.a.non.unit.variant", &[]),
            );
        }
    }

    fn check_duplicate_enum_variants(&mut self, body: &PsiNode<RsEnumBody>) {
        let db = self.db;
        struct VariantInfo {
            variant: PsiNode<RsEnumVariant>,
            already_reported: bool,
        }

        let Some(enum_) = body.parent(db).and_then(|it| it.cast::<RsEnumItem>()) else {
            return;
        };
        let repr_type = Ty::integer(enum_.repr_type(db));
        let mut discr_counter: i64 = 0;
        let mut index_to_variant: FxHashMap<i64, VariantInfo> = FxHashMap::default();
        for variant in body.enum_variant_list(db) {
            let expr = variant
                .syntax_node(db)
                .variant_discriminant()
                .and_then(|it| it.expr())
                .map(PsiNode::new);
            let int = match expr {
                Some(expr) => match expr.evaluate(db, &repr_type, None).as_long() {
                    Some(value) => Some(value),
                    None => return,
                },
                None => None,
            };
            let idx = int.unwrap_or(discr_counter);
            discr_counter = idx.wrapping_add(1);

            match index_to_variant.get_mut(&idx) {
                Some(previous) => {
                    self.add(RsDiagnostic::duplicate_enum_discriminant(db, variant, idx));
                    if !previous.already_reported {
                        previous.already_reported = true;
                        let previous_variant = previous.variant.clone();
                        self.add(RsDiagnostic::duplicate_enum_discriminant(
                            db,
                            previous_variant,
                            idx,
                        ));
                    }
                }
                None => {
                    index_to_variant.insert(
                        idx,
                        VariantInfo {
                            variant,
                            already_reported: false,
                        },
                    );
                }
            }
        }
    }

    fn check_call_expr(&mut self, call: &PsiNode<RsCallExpr>) {
        let db = self.db;
        let Some(callee) = call.expr(db) else {
            return;
        };
        let resolved = callee
            .cast::<RsPathExpr>()
            .and_then(|it| it.path(db))
            .and_then(|it| it.reference(db))
            .and_then(|it| it.resolve(db));
        self.check_not_calling_drop(resolved, node_element(&callee, db));
    }

    fn check_trait_ref(&mut self, trait_ref: &PsiNode<RsTraitRef>) {
        let db = self.db;
        let Some(item) = trait_ref
            .path(db)
            .and_then(|it| it.reference(db))
            .and_then(|it| it.resolve(db))
            .and_then(|it| it.cast::<AnyRsItemElement>())
        else {
            return;
        };
        if !matches!(
            item,
            AnyRsItemElement::TraitItem(_) | AnyRsItemElement::TraitAlias(_)
        ) {
            self.add(RsDiagnostic::new(
                trait_ref.node_key(),
                RsDiagnosticKind::NotTraitError {
                    found: item.clone(),
                },
            ));
        }

        let is_fn_like = is_fn_like_trait(db, &item);
        let parenthesized = trait_ref.parenthesized(db);
        let message = if is_fn_like && !parenthesized {
            Some(RsBundle::message(
                "inspection.message.precise.format.fn.family.traits.type.parameters.subject.to.change",
                &[],
            ))
        } else if !is_fn_like && parenthesized {
            Some(RsBundle::message(
                "inspection.message.parenthetical.notation.only.stable.when.used.with.fn.family.traits",
                &[],
            ))
        } else {
            None
        };
        if let Some(message) = message {
            let feature = CompilerFeature::unboxed_closures();
            let element = node_element(trait_ref, db);
            self.check_feature_range(
                feature,
                element.clone(),
                Some(element),
                message,
                vec![feature.add_feature_fix(trait_ref.node_key())],
            );
        }
    }

    fn check_dot_expr(&mut self, dot_expr: &PsiNode<RsDotExpr>) {
        let db = self.db;
        let node = dot_expr.syntax_node(db);
        if let Some(field) = node.field_lookup() {
            let field = PsiNode::new(field);
            self.check_reference_is_public(&field, dot_expr);
            self.check_unstable_attribute(&field);
        } else if let Some(method_call) = node.method_call() {
            let method_call = PsiNode::new(method_call);
            self.check_reference_is_public(&method_call, dot_expr);
            self.check_unstable_attribute(&method_call);
            let resolved = method_call.reference(db).and_then(|it| it.resolve(db));
            let element = match method_call.syntax_node(db).identifier() {
                Some(identifier) => SyntaxElement::Token(identifier),
                None => node_element(&method_call, db),
            };
            self.check_not_calling_drop(resolved, element);
        }
    }

    fn check_yield_expr(&mut self, expr: &PsiNode<RsYieldExpr>) {
        let Some(yield_) = expr.syntax_node(self.db).yield_() else {
            return;
        };
        let generators = CompilerFeature::generators();
        let feature = if generators.availability(self.db, expr) == FeatureAvailability::Removed {
            CompilerFeature::coroutines()
        } else {
            generators
        };
        self.check_feature(
            feature,
            SyntaxElement::Token(yield_),
            &RsBundle::message("yield.syntax", &[]),
        );
    }

    /// E0040: Explicit destructor call (call to `Drop::drop()` method on an instance explicitly)
    fn check_not_calling_drop(&mut self, resolved: Option<AnyRsElement>, element: SyntaxElement) {
        let db = self.db;
        let Some(function) = resolved.and_then(|it| it.cast::<PsiNode<RsFunction>>()) else {
            return;
        };
        if function.name(db).as_deref() != Some("drop") {
            return;
        }
        let trait_ = match function.owner(db) {
            // core::ops::drop::Drop::drop(x)
            RsAbstractableOwner::Trait(trait_) => Some(trait_),
            // Foo::drop(x), x.drop()
            RsAbstractableOwner::Impl { impl_, .. } => {
                impl_.trait_ref(db).and_then(|it| it.resolve_to_trait(db))
            }
            RsAbstractableOwner::Free | RsAbstractableOwner::Foreign => None,
        };
        let Some(trait_) = trait_ else {
            return;
        };
        if trait_.known_items(db).drop(db).as_ref() == Some(&trait_) {
            self.add(RsDiagnostic::new(
                element_key(&element),
                RsDiagnosticKind::ExplicitCallToDrop,
            ));
        }
    }

    fn check_struct_literal_field(&mut self, field: &PsiNode<RsStructLiteralField>) {
        self.check_reference_is_public(field, field);
    }

    fn check_reference_is_public<R>(&mut self, ref_: &R, o: &impl RsElement)
    where
        R: RsReferenceElement,
    {
        let db = self.db;
        // Usages of private items in the debugger are not annotated
        let in_debugger = o
            .containing_file(db)
            .and_then(|file| file.as_code_fragment().map(|it| it.is_debugger_fragment()))
            .unwrap_or(false);
        if in_debugger {
            return;
        }
        let Some(reference) = ref_.reference(db) else {
            return;
        };
        let Some(highlighted_element) = ref_.reference_name_element(db) else {
            return;
        };
        let Some(reference_name) = ref_.reference_name(db) else {
            return;
        };
        let resolved = if ref_.kind() == SyntaxKind::STRUCT_LITERAL_FIELD {
            reference
                .multi_resolve(db)
                .iter()
                .find_map(Visible::from_element)
        } else {
            reference
                .resolve(db)
                .as_ref()
                .and_then(Visible::from_element)
        };
        let Some(resolved_element) = resolved else {
            return;
        };
        let Some(o_mod) = o.context_strict::<AnyRsMod>(db) else {
            return;
        };
        if resolved_element.is_visible_from(db, &o_mod) {
            return;
        }
        let within_one_crate = resolved_element.crate_root(db) == o.crate_root(db);
        let Some(element) = resolved_element.visibility_owner(db) else {
            return;
        };

        let highlighted = token_key(&highlighted_element);
        let diagnostic = if let Some(field) = element.cast::<RsNamedFieldDecl>() {
            let struct_name = field
                .ancestor_strict::<PsiNode<RsStructItem>>(db)
                .and_then(|it| it.crate_relative_path(db))
                .map(|it| it.strip_prefix("::").unwrap_or(&it).to_owned())
                .unwrap_or_default();
            let field_name = field.name(db);
            RsDiagnostic::new(
                highlighted,
                RsDiagnosticKind::StructFieldAccessError {
                    field_name: reference_name,
                    struct_name: struct_name.into(),
                    fix: MakePublicFix::create_if_compatible(
                        db,
                        &element,
                        field_name.as_deref(),
                        within_one_crate,
                    )
                    .map(ide_fix),
                },
            )
        } else if ref_.kind() == SyntaxKind::METHOD_CALL {
            RsDiagnostic::new(
                highlighted,
                RsDiagnosticKind::AccessError {
                    error_code: RsErrorCode::E0624,
                    item_type: SmolStr::new_static("Method"),
                    fix: MakePublicFix::create_if_compatible(
                        db,
                        &element,
                        Some(&reference_name),
                        within_one_crate,
                    )
                    .map(ide_fix),
                },
            )
        } else {
            let item_type = match AnyRsItemElement::from_psi_node(element.clone()) {
                Some(item) => item.item_kind_name(db).capitalized(),
                None => "Item".to_owned(),
            };
            RsDiagnostic::new(
                highlighted,
                RsDiagnosticKind::AccessError {
                    error_code: RsErrorCode::E0603,
                    item_type: item_type.into(),
                    fix: MakePublicFix::create_if_compatible(
                        db,
                        &element,
                        Some(&reference_name),
                        within_one_crate,
                    )
                    .map(ide_fix),
                },
            )
        };
        self.add(diagnostic);
    }

    fn check_unstable_attribute<R>(&mut self, ref_: &R)
    where
        R: RsReferenceElement,
    {
        let db = self.db;
        let Some(start_element) = ref_
            .reference_name_element(db)
            .filter(|it| it.kind() == SyntaxKind::IDENTIFIER.raw())
        else {
            return;
        };
        if ref_.containing_crate(db).origin() == PackageOrigin::Stdlib {
            return;
        }
        let Some(element) = ref_
            .reference(db)
            .and_then(|it| it.resolve(db))
            .and_then(|it| it.cast::<AnyRsOuterAttributeOwner>())
        else {
            return;
        };
        for attr in element.query_attributes(db).unstable_attributes(db) {
            let Some(meta_items) = attr.meta_item_args(db).map(|it| it.meta_item_list(db)) else {
                continue;
            };
            let single_value = |name: &str| {
                let mut matching = meta_items
                    .iter()
                    .filter(|it| it.name(db).as_deref() == Some(name));
                match (matching.next(), matching.next()) {
                    (Some(item), None) => item.value(db),
                    _ => None,
                }
            };
            let Some(feature_name) = single_value("feature") else {
                continue;
            };
            let reason_suffix = single_value("reason")
                .map(|reason| format!(": {reason}"))
                .unwrap_or_default();
            let feature = CompilerFeature::find(&feature_name)
                .cloned()
                .unwrap_or_else(|| {
                    CompilerFeature::new(feature_name.as_str().into(), FeatureState::Active, None)
                });
            let message = RsBundle::message(
                "inspection.message.unstable",
                &[&feature_name, &reason_suffix],
            );
            self.check_feature_range(
                &feature,
                SyntaxElement::Token(start_element.clone()),
                None,
                message,
                Vec::new(),
            );
        }
    }

    fn check_infer_type(&mut self, type_: &PsiNode<RsInferType>) {
        let db = self.db;
        let Some(type_reference) = type_.cast::<RsTypeReference>() else {
            return;
        };
        let Some(owner) = type_reference.owner(db).parent(db) else {
            return;
        };
        let owner_parent = owner.parent(db);
        let owner_grand_parent = owner_parent.as_ref().and_then(|it| it.parent(db));
        let forbidden = (has_kind(&owner, SyntaxKind::VALUE_PARAMETER)
            && is_kind(owner_grand_parent.as_ref(), SyntaxKind::FUNCTION))
            || (has_kind(&owner, SyntaxKind::RET_TYPE)
                && is_kind(owner_parent.as_ref(), SyntaxKind::FUNCTION))
            || has_kind(&owner, SyntaxKind::CONSTANT)
            || (AnyRsFieldDecl::can_cast(owner.raw_kind())
                && (is_kind(owner_grand_parent.as_ref(), SyntaxKind::STRUCT_ITEM)
                    || is_kind(owner_grand_parent.as_ref(), SyntaxKind::ENUM_VARIANT)));
        if forbidden {
            self.add(RsDiagnostic::new(
                type_.node_key(),
                RsDiagnosticKind::TypePlaceholderForbiddenError,
            ));
        }
    }

    fn check_pat_box(&mut self, box_: &PsiNode<RsPatBox>) {
        let Some(token) = box_.syntax_node(self.db).box_() else {
            return;
        };
        self.check_feature(
            CompilerFeature::box_patterns(),
            SyntaxElement::Token(token),
            &RsBundle::message("box.pattern.syntax", &[]),
        );
    }

    fn check_pat_field(&mut self, field: &PsiNode<RsPatField>) {
        let Some(box_) = field.syntax_node(self.db).box_() else {
            return;
        };
        self.check_feature(
            CompilerFeature::box_patterns(),
            SyntaxElement::Token(box_),
            &RsBundle::message("box.pattern.syntax", &[]),
        );
    }

    fn check_pat_binding(&mut self, binding: &PsiNode<RsPatBinding>) {
        if let Some(list) = binding.ancestor_strict::<PsiNode<RsValueParameterList>>(self.db) {
            self.check_duplicates(binding, Some(list.upcast()), true);
        }
    }

    fn check_pat_rest(&mut self, pat_rest: &PsiNode<RsPatRest>) {
        let db = self.db;
        let parent = pat_rest.parent(db);
        let in_slice = is_kind(parent.as_ref(), SyntaxKind::PAT_SLICE)
            || (is_kind(parent.as_ref(), SyntaxKind::PAT_IDENT)
                && is_kind(
                    parent.as_ref().and_then(|it| it.parent(db)).as_ref(),
                    SyntaxKind::PAT_SLICE,
                ));
        if in_slice {
            self.check_feature(
                CompilerFeature::slice_patterns(),
                node_element(pat_rest, db),
                &RsBundle::message("subslice.patterns", &[]),
            );
        }
    }

    fn check_pat_range(&mut self, range: &PsiNode<RsPatRange>) {
        let db = self.db;
        let start = range.start(db);
        let end = range.end(db);
        if range.is_exclusive(db) && end.is_some() {
            self.check_feature_with_fixes(
                CompilerFeature::exclusive_range_pattern(),
                node_element(range, db),
                &RsBundle::message("exclusive.range.patterns", &[]),
                vec![ide_fix(ReplaceWithInclusiveRangeFix::new(
                    db,
                    range.clone(),
                ))],
                Vec::new(),
            );
        }

        if start.is_none() && end.is_some() {
            self.check_feature(
                CompilerFeature::half_open_range_patterns(),
                node_element(range, db),
                &RsBundle::message("half.open.range.patterns", &[]),
            );
        }

        let dotdot = range.syntax_node(db).dotdot();
        let Some(op) = range.op(db).filter(|op| Some(op) != dotdot.as_ref()) else {
            return;
        };
        if start.is_some() && end.is_none() {
            self.add(RsDiagnostic::new(
                token_key(&op),
                RsDiagnosticKind::InclusiveRangeWithNoEndError,
            ));
        }
    }

    fn check_path(&mut self, path: &PsiNode<RsPath>) {
        let db = self.db;
        if path.is_inside_doc_link(db) {
            return;
        }
        if !self.check_self_import(path) {
            return;
        }
        if !self.check_capture_variable_from_outer_function(path) {
            return;
        }

        let node = path.syntax_node(db);
        let qualifier = path.path(db);
        if qualifier
            .as_ref()
            .is_none_or(|it| is_valid_self_super_prefix(db, it))
            && !is_valid_self_super_prefix(db, path)
        {
            let Some(element) = path.reference_name_element(db) else {
                return;
            };
            self.create_error_annotation(
                &SyntaxElement::Token(element),
                RsBundle::message(
                    "inspection.message.invalid.path.self.super.are.allowed.only.at.beginning",
                    &[],
                ),
                Vec::new(),
            );
            return;
        }

        let parent = path.parent(db);
        if node.self_().is_some()
            && !is_kind(parent.as_ref(), SyntaxKind::PATH)
            && !is_kind(parent.as_ref(), SyntaxKind::USE_SPECK)
            && !is_kind(parent.as_ref(), SyntaxKind::VIS_RESTRICTION)
        {
            let Some(function) = path.ancestor_strict::<PsiNode<RsFunction>>(db) else {
                self.create_error_annotation(
                    &node_element(path, db),
                    RsBundle::message(
                        "inspection.message.self.value.not.available.in.this.context",
                        &[],
                    ),
                    Vec::new(),
                );
                return;
            };

            if function.self_parameter(db).is_none() {
                self.add(RsDiagnostic::new(
                    path.node_key(),
                    RsDiagnosticKind::SelfInStaticMethodError { function },
                ));
            }
        }

        let crate_ = node.crate_();
        let use_speck = path.ancestor_strict::<PsiNode<RsUseSpeck>>(db);
        let edition = path.edition(db);

        // `pub(crate)` should be annotated
        if let Some(crate_) = crate_
            && (qualifier.is_some()
                || path
                    .ancestor_strict::<PsiNode<RsVisRestriction>>(db)
                    .is_none())
        {
            if qualifier.is_some()
                || use_speck
                    .as_ref()
                    .is_some_and(|it| it.qualifier(db).is_some())
            {
                self.add(RsDiagnostic::new(
                    token_key(&crate_),
                    RsDiagnosticKind::UndeclaredTypeOrModule,
                ));
            } else if edition == Some(Edition::Edition2015) {
                self.check_feature(
                    CompilerFeature::crate_in_paths(),
                    SyntaxElement::Token(crate_),
                    &RsBundle::message("crate.in.paths", &[]),
                );
            }
        }

        self.check_reference_is_public(path, path);
        self.check_unstable_attribute(path);
    }

    fn check_self_import(&mut self, path: &PsiNode<RsPath>) -> bool {
        let db = self.db;
        if !is_self_import(db, path) {
            return true;
        }
        let Some(element) = path.reference_name_element(db) else {
            return true;
        };
        let Some(parent2) = path.parent(db).and_then(|it| it.parent(db)) else {
            return true;
        };
        match parent2.kind() {
            SyntaxKind::USE_ITEM => {
                self.add(RsDiagnostic::new(
                    token_key(&element),
                    RsDiagnosticKind::SelfImportNotInUseGroup,
                ));
                false
            }
            SyntaxKind::USE_GROUP => {
                let parent3 = parent2.parent(db);
                let parent4 = parent3.as_ref().and_then(|it| it.parent(db));
                let parent3_speck = parent3.as_ref().and_then(|it| it.cast::<RsUseSpeck>());
                if is_kind(parent4.as_ref(), SyntaxKind::USE_ITEM)
                    && parent3_speck.is_some_and(|it| it.path(db).is_none())
                    && path.path(db).is_none()
                {
                    self.add(RsDiagnostic::new(
                        token_key(&element),
                        RsDiagnosticKind::SelfImportInUseGroupWithEmptyPrefix,
                    ));
                    return false;
                }
                true
            }
            _ => true,
        }
    }

    fn check_capture_variable_from_outer_function(&mut self, path: &PsiNode<RsPath>) -> bool {
        let db = self.db;
        if path.has_colon_colon(db) || is_kind(path.parent(db).as_ref(), SyntaxKind::PATH) {
            return true;
        }
        let Some(declaration) = path
            .reference(db)
            .and_then(|it| it.resolve(db))
            .and_then(|it| it.cast::<PsiNode<RsPatBinding>>())
        else {
            return true;
        };
        let Some(AnyRsFunctionOrLambda::Function(inner_function)) =
            path.ancestor_strict::<AnyRsFunctionOrLambda>(db)
        else {
            return true;
        };
        let Some(function) = declaration.ancestor_strict::<AnyRsFunctionOrLambda>(db) else {
            return true;
        };
        if function.node_key() == inner_function.node_key()
            || !function.is_ancestor_of(db, &inner_function)
        {
            return true;
        }
        let fix = (|| {
            if inner_function
                .ancestor_strict::<AnyRsFunctionOrLambda>(db)
                .as_ref()
                != Some(&function)
            {
                return None;
            }
            if inner_function.type_parameter_list(db).is_some() {
                return None;
            }
            if !is_kind(inner_function.parent(db).as_ref(), SyntaxKind::BLOCK) {
                return None;
            }
            Some(ide_fix(ConvertFunctionToClosureFix::new(
                inner_function.clone(),
            )))
        })();
        self.add(RsDiagnostic::new(
            path.node_key(),
            RsDiagnosticKind::CannotCaptureDynamicEnvironment { fix },
        ));
        false
    }

    fn check_const_parameter(&mut self, const_parameter: &PsiNode<RsConstParameter>) {
        if let Some(owner) = AnyRsInferenceContextOwner::from_psi_node(const_parameter.upcast()) {
            self.collect_diagnostics(&owner);
        }
        self.check_const_generics(const_parameter);
        self.check_duplicates_in_context(const_parameter);
    }

    fn check_lifetime_parameter(&mut self, lifetime_parameter: &PsiNode<RsLifetimeParameter>) {
        let db = self.db;
        if is_illegal_lifetime_name(
            lifetime_parameter.name(db).as_deref(),
            lifetime_parameter.edition(db),
        ) {
            self.add(RsDiagnostic::new(
                lifetime_parameter.node_key(),
                RsDiagnosticKind::IllegalLifetimeName,
            ));
        }

        self.check_reserved_lifetime_name(lifetime_parameter);
        self.check_duplicates_in_context(lifetime_parameter);
    }

    fn check_reserved_lifetime_name(&mut self, lifetime_parameter: &PsiNode<RsLifetimeParameter>) {
        let Some(quote_identifier) = lifetime_parameter.syntax_node(self.db).quote_identifier()
        else {
            return;
        };
        let lifetime_name = quote_identifier.text();
        if RsNamesValidator::RESERVED_LIFETIME_NAMES.contains(&lifetime_name) {
            self.add(RsDiagnostic::new(
                lifetime_parameter.node_key(),
                RsDiagnosticKind::ReservedLifetimeNameError {
                    lifetime_name: SmolStr::new(lifetime_name),
                },
            ));
        }
    }

    fn check_vis(&mut self, vis: &PsiNode<RsVis>) {
        let db = self.db;
        let parent = vis.parent(db);
        if is_kind(parent.as_ref(), SyntaxKind::IMPL_ITEM)
            || is_kind(parent.as_ref(), SyntaxKind::FOREIGN_MOD_ITEM)
            || is_kind(parent.as_ref(), SyntaxKind::ENUM_VARIANT)
            || is_in_trait(db, vis)
            || is_in_trait_impl(db, vis)
            || is_in_enum_variant_field(db, vis)
        {
            self.add(RsDiagnostic::new(
                vis.node_key(),
                RsDiagnosticKind::UnnecessaryVisibilityQualifierError {
                    element: vis.clone(),
                },
            ));
        }
    }

    fn check_vis_restriction(&mut self, vis_restriction: &PsiNode<RsVisRestriction>) {
        let db = self.db;
        let Some(path) = vis_restriction.path(db) else {
            return;
        };
        let has_in = vis_restriction.syntax_node(db).in_().is_some();
        // pub(foo) or pub(super::bar)
        if !has_in && (path.path(db).is_some() || path.path_kind(db) == PathKind::Identifier) {
            self.add(RsDiagnostic::incorrect_visibility_restriction(
                db,
                vis_restriction.clone(),
            ));
        }
        if has_in {
            let Some(restricted_mod) = path.reference(db).and_then(|it| it.resolve(db)) else {
                return;
            };
            let Some(item_mod) = vis_restriction.containing_mod(db) else {
                return;
            };
            let is_super_mod = restricted_mod
                .cast::<AnyRsMod>()
                .is_some_and(|it| item_mod.super_mods(db).contains(&it));
            if !is_super_mod {
                self.add(RsDiagnostic::new(
                    path.node_key(),
                    RsDiagnosticKind::VisibilityRestrictionMustBeAncestorModule,
                ));
            }
        }
    }

    fn check_let_decl(&mut self, let_decl: &PsiNode<RsLetDecl>) {
        let db = self.db;
        let Some(pat) = let_decl.syntax_node(db).pat().map(PsiNode::new) else {
            return;
        };
        if let_decl.syntax_node(db).let_else_branch().is_some() && pat.is_irrefutable(db) {
            self.check_feature(
                CompilerFeature::irrefutable_let_patterns(),
                node_element(&pat, db),
                &RsBundle::message("irrefutable.let.pattern", &[]),
            );
        }
    }

    fn check_let_else_branch(&mut self, else_branch: &PsiNode<RsLetElseBranch>) {
        self.check_feature(
            CompilerFeature::let_else(),
            node_element(else_branch, self.db),
            &RsBundle::message("let.else", &[]),
        );
    }

    fn check_label(&mut self, label: &PsiNode<RsLabel>) {
        let db = self.db;
        let resolved = label
            .reference(db)
            .map(|it| it.multi_resolve(db))
            .unwrap_or_default();
        if resolved.is_empty() {
            let kind = if resolve_label_reference(db, label, true).is_empty() {
                RsDiagnosticKind::UndeclaredLabelError {
                    element: label.upcast(),
                }
            } else {
                RsDiagnosticKind::UnreachableLabelError {
                    element: label.upcast(),
                }
            };
            self.add(RsDiagnostic::new(label.node_key(), kind));
        }
        let label_name = label.reference_name(db).unwrap_or_default();
        if is_invalid_label_name(&label_name, label.edition(db)) {
            self.add(RsDiagnostic::new(
                label.node_key(),
                RsDiagnosticKind::InvalidLabelName { label_name },
            ));
        }
    }

    fn check_label_decl(&mut self, label_decl: &PsiNode<RsLabelDecl>) {
        let db = self.db;
        let Some(label_name) = label_decl.name(db) else {
            return;
        };
        if is_invalid_label_name(&label_name, label_decl.edition(db)) {
            let element = label_decl
                .syntax_node(db)
                .quote_identifier()
                .map_or_else(|| label_decl.node_key(), |it| token_key(&it));
            self.add(RsDiagnostic::new(
                element,
                RsDiagnosticKind::InvalidLabelName { label_name },
            ));
        }
    }

    fn check_lifetime(&mut self, lifetime: &PsiNode<RsLifetime>) {
        let db = self.db;
        if is_illegal_lifetime_name(lifetime.name(db).as_deref(), lifetime.edition(db)) {
            self.add(RsDiagnostic::new(
                lifetime.node_key(),
                RsDiagnosticKind::IllegalLifetimeName,
            ));
        }

        if !lifetime.is_predefined(db)
            && lifetime
                .reference(db)
                .map(|it| it.multi_resolve(db))
                .unwrap_or_default()
                .is_empty()
        {
            self.add(RsDiagnostic::new(
                lifetime.node_key(),
                RsDiagnosticKind::UndeclaredLifetimeError {
                    lifetime: lifetime.clone(),
                },
            ));
        }
    }

    fn check_match_arm_guard(&mut self, guard: &PsiNode<RsMatchArmGuard>) {
        let Some(RsExpr::LetExpr(expr)) = guard.syntax_node(self.db).expr() else {
            return;
        };
        let Some(let_) = expr.let_() else {
            return;
        };
        self.check_feature(
            CompilerFeature::if_let_guard(),
            SyntaxElement::Token(let_),
            &RsBundle::message("if.let.guard", &[]),
        );
    }

    fn check_mod_decl(&mut self, mod_decl: &PsiNode<RsModDeclItem>) {
        let db = self.db;
        self.check_duplicates_in_context(mod_decl);
        let path_attribute = mod_decl.path_attribute(db);

        // Mods inside blocks require explicit path attribute
        // https://github.com/rust-lang/rust/pull/31534
        if mod_decl.is_local(db) && path_attribute.is_none() {
            let message = RsBundle::message(
                "inspection.message.cannot.declare.non.inline.module.inside.block.unless.it.has.path.attribute",
                &[],
            );
            self.create_error_annotation(&node_element(mod_decl, db), message, Vec::new());
            return;
        }

        let owns_directory = mod_decl
            .containing_mod(db)
            .is_some_and(|it| it.owns_directory(db));
        if !owns_directory && path_attribute.is_none() {
            let feature = CompilerFeature::non_modrs_mods();
            let availability = feature.availability(db, mod_decl);
            if matches!(
                availability,
                FeatureAvailability::NotAvailable | FeatureAvailability::CanBeAdded
            ) {
                // There is no warning if there is no Cargo project associated with the current
                // module: without it, we can't know for sure that a module is not a directory
                // owner.
                if mod_decl.cargo_workspace(db).is_some() {
                    let add_module = AddModuleFileFix::create_fixes(db, mod_decl, true)
                        .into_iter()
                        .map(ide_fix)
                        .collect();
                    self.check_feature_with_fixes(
                        feature,
                        node_element(mod_decl, db),
                        &RsBundle::message("mod.statements.in.non.mod.rs.files", &[]),
                        add_module,
                        Vec::new(),
                    );
                }
                return;
            }
        }

        let resolved = mod_decl.reference(db).and_then(|it| it.resolve(db));
        if resolved.is_none() && mod_decl.syntax_node(db).semicolon().is_some() {
            self.add(RsDiagnostic::module_not_found(db, mod_decl.clone()));
        }
    }

    fn check_impl(&mut self, impl_: &PsiNode<RsImplItem>) {
        let db = self.db;
        self.check_impl_for_non_adt_error(impl_);
        self.check_const_trait_impl(impl_);
        self.check_inherent_impl_same_crate(impl_);
        self.check_impl_dyn_auto_trait(impl_);
        let Some(trait_ref) = impl_.trait_ref(db) else {
            return;
        };
        let Some(trait_) = trait_ref.resolve_to_trait(db) else {
            return;
        };
        self.check_forbidden_impl(&trait_ref, &trait_);
        self.check_impl_drop_for_non_adt_error(impl_, &trait_ref, &trait_);
        self.check_super_trait_implemented(impl_, &trait_);
        self.check_impl_both_copy_and_drop_for_impl(impl_, &trait_);
        self.check_trait_impl_orphan_rules(impl_);
        self.check_impl_for_copy(impl_, &trait_);
        self.check_impl_fn_family_trait(&trait_ref, &trait_);
        let Some(trait_name) = trait_.name(db) else {
            return;
        };

        let may_dangle = impl_
            .type_parameters(db)
            .iter()
            .any(|it| it.query_attributes(db).has_atom_attribute(db, "may_dangle"))
            || impl_
                .lifetime_parameters(db)
                .iter()
                .any(|it| it.query_attributes(db).has_atom_attribute(db, "may_dangle"));
        let attr_requiring_unsafe_impl = may_dangle.then_some("may_dangle");

        let impl_is_unsafe = RsUnsafetyOwner::is_unsafe(impl_, db);
        let trait_is_unsafe = RsUnsafetyOwner::is_unsafe(&trait_, db);
        let is_negative = impl_.syntax_node(db).excl().is_some();
        let trait_ref_key = trait_ref.node_key();
        let kind = if impl_is_unsafe && is_negative {
            Some(RsDiagnosticKind::UnsafeNegativeImplementationError)
        } else if impl_is_unsafe && !trait_is_unsafe && attr_requiring_unsafe_impl.is_none() {
            Some(RsDiagnosticKind::UnsafeTraitImplError { trait_name })
        } else if !impl_is_unsafe && trait_is_unsafe && !is_negative {
            Some(RsDiagnosticKind::TraitMissingUnsafeImplError { trait_name })
        } else if !impl_is_unsafe && !trait_is_unsafe && !is_negative {
            attr_requiring_unsafe_impl.map(|attr| {
                RsDiagnosticKind::TraitMissingUnsafeImplAttributeError {
                    attr_requiring_unsafe_impl: SmolStr::new_static(attr),
                }
            })
        } else {
            None
        };
        if let Some(kind) = kind {
            self.add(RsDiagnostic::new(trait_ref_key, kind));
        }
    }

    fn check_super_trait_implemented(
        &mut self,
        impl_: &PsiNode<RsImplItem>,
        trait_: &PsiNode<RsTraitItem>,
    ) {
        let db = self.db;
        if !is_unit_test_mode()
            && !matches!(
                macro_expansion_manager(db).macro_expansion_mode(db),
                MacroExpansionMode::New { .. }
            )
        {
            return;
        }

        let Some(trait_ref) = impl_.trait_ref(db) else {
            return;
        };
        let Some(type_ref) = impl_.type_reference(db) else {
            return;
        };
        let type_ = type_ref.norm_type(db);
        // If the type is not fully known, another error is reported, like E0412
        if type_.contains_ty_of_class(Ty::is_unknown) {
            return;
        }
        let Some(supertraits) = trait_.type_param_bounds(db).map(|bounds| {
            bounds
                .polybound_list(db)
                .into_iter()
                .filter_map(|it| it.bound(db))
                .collect::<Vec<_>>()
        }) else {
            return;
        };
        let lookup = impl_.impl_lookup(db);

        let mut self_subst = IndexMap::default();
        self_subst.insert(TyTypeParameter::self_(), type_.clone());
        let self_subst = self_subst.to_type_subst();
        let substitution = &impl_
            .implemented_trait(db)
            .map(|it| it.subst)
            .unwrap_or_else(Substitution::empty)
            .substitute_in_values(&self_subst)
            + &self_subst;
        let mut fix_registered = false;

        for bound in supertraits {
            let Some(required_trait) = bound.trait_ref(db) else {
                continue;
            };
            let Some(bound_trait) = required_trait.resolve_to_bound_trait(db) else {
                continue;
            };
            let locally_bound_trait = lookup.ctx().fully_normalize_associated_types_in(
                &lookup,
                &bound_trait.substitute(&substitution),
            );
            if locally_bound_trait.contains_ty_of_class(Ty::is_unknown) {
                continue;
            }

            let can_select =
                lookup.can_select(&TraitRef::new(type_.clone(), locally_bound_trait), 0);
            if !can_select {
                let missing_trait = required_trait.get_stub_only_text(db, &substitution, true);
                let fix = if fix_registered {
                    None
                } else {
                    fix_registered = true;
                    let start = impl_
                        .syntax_node(db)
                        .impl_()
                        .map_or_else(|| impl_.text_range().start(), |it| it.text_range().start());
                    let range = TextRange::new(start, type_ref.text_range().end());
                    Some(QuickFixWithRange::new(
                        ide_fix(AddMissingSupertraitImplFix::new(impl_.clone())),
                        Some(range),
                    ))
                };
                self.add(RsDiagnostic::new(
                    trait_ref.node_key(),
                    RsDiagnosticKind::SuperTraitIsNotImplemented {
                        element: trait_ref.clone(),
                        type_: type_.clone(),
                        missing_trait: missing_trait.into(),
                        fix,
                    },
                ));
            }
        }
    }

    /// E0118: Can impl only `struct`s, `enum`s and `union`s (when not implementing a trait)
    fn check_impl_for_non_adt_error(&mut self, impl_: &PsiNode<RsImplItem>) {
        let db = self.db;
        if impl_.syntax_node(db).for_().is_some() {
            return;
        }
        let Some(type_ref) = impl_.type_reference(db) else {
            return;
        };
        if type_ref.skip_parens(db).kind() == SyntaxKind::TRAIT_TYPE {
            return;
        }
        let type_ = type_ref.raw_type(db);
        if impl_.query_attributes(db).lang_attribute(db).is_some() {
            // There are special rules for #[lang] items, see
            // https://doc.rust-lang.org/unstable-book/language-features/lang-items.html
            return;
        }
        if !matches!(
            type_.kind(),
            TyKind::Adt(_) | TyKind::TraitObject(_) | TyKind::Unknown
        ) {
            self.add(RsDiagnostic::new(
                type_ref.node_key(),
                RsDiagnosticKind::ImplForNonAdtError,
            ));
        }
    }

    fn check_const_trait_impl(&mut self, impl_: &PsiNode<RsImplItem>) {
        let Some(const_) = impl_.syntax_node(self.db).const_() else {
            return;
        };
        self.check_feature(
            CompilerFeature::const_trait_impl(),
            SyntaxElement::Token(const_),
            &RsBundle::message("const.trait.impls", &[]),
        );
    }

    /// E0322: Explicit impls for the `Sized` trait are not permitted
    /// E0328: Explicit impls for the `Unsize` trait are not permitted
    fn check_forbidden_impl(
        &mut self,
        trait_ref: &PsiNode<RsTraitRef>,
        trait_: &PsiNode<RsTraitItem>,
    ) {
        let db = self.db;
        let items = trait_.known_items(db);
        if items.sized(db).as_ref() == Some(trait_) {
            self.add(RsDiagnostic::new(
                trait_ref.node_key(),
                RsDiagnosticKind::ImplSizedError,
            ));
        }
        if items.unsize(db).as_ref() == Some(trait_) {
            self.add(RsDiagnostic::new(
                trait_ref.node_key(),
                RsDiagnosticKind::ImplUnsizeError,
            ));
        }
    }

    /// E0120: Drop can be only implemented by structs and enums
    fn check_impl_drop_for_non_adt_error(
        &mut self,
        impl_: &PsiNode<RsImplItem>,
        trait_ref: &PsiNode<RsTraitRef>,
        trait_: &PsiNode<RsTraitItem>,
    ) {
        let db = self.db;
        if trait_.known_items(db).drop(db).as_ref() != Some(trait_) {
            return;
        }
        let is_adt_or_unknown = impl_
            .type_reference(db)
            .is_none_or(|it| matches!(it.norm_type(db).kind(), TyKind::Adt(_)));
        if is_adt_or_unknown {
            return;
        }
        self.add(RsDiagnostic::new(
            trait_ref.node_key(),
            RsDiagnosticKind::ImplDropForNonAdtError,
        ));
    }

    fn check_impl_both_copy_and_drop_for_impl(
        &mut self,
        impl_: &PsiNode<RsImplItem>,
        trait_: &PsiNode<RsTraitItem>,
    ) {
        let db = self.db;
        let Some(self_ty) = impl_.type_reference(db).map(|it| it.norm_type(db)) else {
            return;
        };
        let Some(trait_ref) = impl_.trait_ref(db) else {
            return;
        };
        self.check_impl_both_copy_and_drop(&self_ty, trait_ref.node_key(), trait_);
    }

    fn check_impl_both_copy_and_drop_for_attr(&mut self, attr: &AnyRsAttr) {
        let db = self.db;
        // `#[derive(std::marker::Copy)]` is not supported
        let Some(derive_copy) = attr
            .meta_item(db)
            .and_then(|it| it.meta_item_args(db))
            .and_then(|args| {
                args.meta_item_list(db)
                    .into_iter()
                    .find(|it| it.name(db).as_deref() == Some("Copy"))
            })
        else {
            return;
        };
        let Some(self_type) = attr
            .parent(db)
            .and_then(AnyRsStructOrEnumItemElement::from_psi_node)
            .map(|it| it.declared_type(db))
        else {
            return;
        };
        let Some(copy) = attr.known_items(db).copy(db) else {
            return;
        };
        self.check_impl_both_copy_and_drop(&self_type, derive_copy.node_key(), &copy);
    }

    /// E0184: Cannot implement both Copy and Drop
    fn check_impl_both_copy_and_drop(
        &mut self,
        self_: &Ty,
        element: NodeKey,
        trait_: &PsiNode<RsTraitItem>,
    ) {
        let db = self.db;
        let items = trait_.known_items(db);
        let opposite_trait = if items.drop(db).as_ref() == Some(trait_) {
            items.copy(db)
        } else if items.copy(db).as_ref() == Some(trait_) {
            items.drop(db)
        } else {
            None
        };
        let Some(opposite_trait) = opposite_trait else {
            return;
        };
        let lookup = trait_.impl_lookup(db);
        let opposite = opposite_trait.with_subst(db, &[]);
        if !lookup.can_select(&TraitRef::new(self_.clone(), opposite), 0) {
            return;
        }
        self.add(RsDiagnostic::new(
            element,
            RsDiagnosticKind::ImplBothCopyAndDropError,
        ));
    }

    /// E0116: Cannot define inherent `impl` for a type outside the crate where the type is
    /// defined
    fn check_inherent_impl_same_crate(&mut self, impl_: &PsiNode<RsImplItem>) {
        let db = self.db;
        // Trait impls are checked in `check_trait_impl_orphan_rules`
        if impl_.trait_ref(db).is_some() {
            return;
        }
        let Some(type_reference) = impl_.type_reference(db) else {
            return;
        };
        let element = match type_reference.raw_type(db).kind() {
            TyKind::Adt(adt) => adt.item.psi(),
            TyKind::TraitObject(trait_object) => {
                if !trait_object.has_non_auto_trait(db) {
                    return;
                }
                let Some(base_trait) = trait_object.base_trait(db) else {
                    return;
                };
                base_trait.upcast()
            }
            _ => return,
        };
        if *impl_.containing_crate(db) != *element.containing_crate(db) {
            self.add(RsDiagnostic::new(
                type_reference.node_key(),
                RsDiagnosticKind::InherentImplDifferentCrateError,
            ));
        }
    }

    fn check_impl_dyn_auto_trait(&mut self, impl_: &PsiNode<RsImplItem>) {
        let db = self.db;
        if impl_.trait_ref(db).is_some() {
            return;
        }
        let Some(type_ref) = impl_.type_reference(db) else {
            return;
        };
        let type_ = type_ref.raw_type(db);
        let TyKind::TraitObject(trait_object) = type_.kind() else {
            return;
        };
        if trait_object.has_non_auto_trait(db) || trait_object.has_unresolved_bound {
            return;
        }
        self.add(RsDiagnostic::new(
            type_ref.node_key(),
            RsDiagnosticKind::CannotImplForDynAutoTraitError,
        ));
    }

    /// E0117: Only traits defined in the current crate can be implemented for arbitrary types
    fn check_trait_impl_orphan_rules(&mut self, impl_: &PsiNode<RsImplItem>) {
        let db = self.db;
        let impl_containing_crate = impl_.containing_crate(db);
        let is_same_crate = |it: &AnyRsElement| *it.containing_crate(db) == *impl_containing_crate;
        if !check_orphan_rules(db, impl_, &is_same_crate) {
            let Some(trait_ref) = impl_.trait_ref(db) else {
                return;
            };
            self.add(RsDiagnostic::new(
                trait_ref.node_key(),
                RsDiagnosticKind::TraitImplOrphanRulesError,
            ));
        }
    }

    fn check_impl_for_copy(&mut self, impl_: &PsiNode<RsImplItem>, trait_: &PsiNode<RsTraitItem>) {
        let db = self.db;
        if trait_.known_items(db).copy(db).as_ref() != Some(trait_) {
            return;
        }
        let Some(type_) = impl_.type_reference(db) else {
            return;
        };
        let ty = type_.norm_type(db);
        // It is ok to impl Copy for ADTs, and other types get a different error than E0206
        let allowed = ty.is_primitive()
            || match ty.kind() {
                TyKind::Adt(_) | TyKind::Unknown | TyKind::Array(_) | TyKind::Pointer(_) => true,
                TyKind::Reference(reference) => !reference.mutability.is_mut(),
                _ => false,
            };
        if allowed {
            return;
        }
        self.add(RsDiagnostic::new(
            type_.node_key(),
            RsDiagnosticKind::ImplCopyForWrongTypeError,
        ));
    }

    fn check_impl_fn_family_trait(
        &mut self,
        trait_ref: &PsiNode<RsTraitRef>,
        trait_: &PsiNode<RsTraitItem>,
    ) {
        let db = self.db;
        if is_fn_like_trait(db, trait_)
            && CompilerFeature::unboxed_closures().availability(db, trait_ref)
                != FeatureAvailability::Available
        {
            self.add(RsDiagnostic::new(
                trait_ref.node_key(),
                RsDiagnosticKind::ManualImplementationOfFnTraitError {
                    fn_type: trait_.name(db).unwrap_or_default(),
                },
            ));
        }
    }

    fn check_type_alias(&mut self, ta: &PsiNode<RsTypeAlias>) {
        let db = self.db;
        let node = ta.syntax_node(db);
        match ta.owner(db) {
            RsAbstractableOwner::Trait(_) => {
                if let Some(type_reference) = node.type_reference() {
                    self.check_feature(
                        CompilerFeature::associated_type_defaults(),
                        SyntaxElement::Node(type_reference.syntax().clone()),
                        &RsBundle::message("associated.type.defaults", &[]),
                    );
                }
                self.check_generic_associated_types(ta);
            }
            RsAbstractableOwner::Impl { is_inherent, .. } => {
                if is_inherent {
                    self.check_feature(
                        CompilerFeature::inherent_associated_types(),
                        node_element(ta, db),
                        &RsBundle::message("inherent.associated.types", &[]),
                    );
                }
                self.check_generic_associated_types(ta);
            }
            RsAbstractableOwner::Foreign => {
                self.check_feature(
                    CompilerFeature::extern_types(),
                    node_element(ta, db),
                    &RsBundle::message("extern.types", &[]),
                );
            }
            RsAbstractableOwner::Free => {}
        }

        self.check_duplicates_in_context(ta);
    }

    fn check_generic_associated_types(&mut self, ta: &PsiNode<RsTypeAlias>) {
        let db = self.db;
        if let Some(type_parameter_list) = ta.type_parameter_list(db)
            && !type_parameter_list
                .get_generic_parameters(db, true, true, true)
                .is_empty()
        {
            self.check_feature(
                CompilerFeature::generic_associated_types(),
                node_element(&type_parameter_list, db),
                &RsBundle::message("generic.associated.types", &[]),
            );
        }
        for where_clause in ta.syntax_node(db).where_clause_list() {
            self.check_feature(
                CompilerFeature::generic_associated_types(),
                SyntaxElement::Node(where_clause.syntax().clone()),
                &RsBundle::message("where.clauses.on.associated.types", &[]),
            );
        }
    }

    fn check_unary(&mut self, o: &PsiNode<RsUnaryExpr>) {
        let db = self.db;
        if let Some(box_) = o.syntax_node(db).box_() {
            let fix = ide_fix(ReplaceBoxSyntaxFix::new(o.clone()));
            self.check_feature_with_fixes(
                CompilerFeature::box_syntax(),
                SyntaxElement::Token(box_),
                &RsBundle::message("box.expression.syntax", &[]),
                Vec::new(),
                vec![fix],
            );
        }

        if let Some(raw) = o.raw(db) {
            self.check_feature(
                CompilerFeature::raw_ref_op(),
                SyntaxElement::Token(raw),
                &RsBundle::message("raw.address.of.syntax", &[]),
            );
        }

        self.check_reference_to_static_mut(o);
    }

    /// `&STATIC_MUT` and `&mut STATIC_MUT` are denied since edition 2024 (`static_mut_refs`);
    /// `&raw const STATIC_MUT` and `&raw mut STATIC_MUT` are the way to go.
    fn check_reference_to_static_mut(&mut self, o: &PsiNode<RsUnaryExpr>) {
        let db = self.db;
        let (message, replacement) = match o.operator_type(db) {
            UnaryOperator::Ref => (
                "inspection.message.shared.reference.to.mutable.static",
                "&raw const ",
            ),
            UnaryOperator::RefMut => (
                "inspection.message.mutable.reference.to.mutable.static",
                "&raw mut ",
            ),
            _ => return,
        };
        let Some(mut operand) = o.expr(db) else {
            return;
        };
        while let Some(inner) = operand.cast::<RsParenExpr>().and_then(|it| it.expr(db)) {
            operand = inner;
        }
        let is_static_mut = operand
            .cast::<RsPathExpr>()
            .and_then(|it| it.path(db))
            .and_then(|path| path.reference(db))
            .and_then(|it| it.resolve(db))
            .and_then(|it| it.cast::<PsiNode<RsConstant>>())
            .is_some_and(|constant| constant.constant_kind(db) == RsConstantKind::MutStatic);
        if !is_static_mut || !o.is_at_least_edition_2024(db) {
            return;
        }

        let mut fixes: Vec<Box<dyn LocalQuickFix>> = Vec::new();
        let operator_range = TextRange::new(o.text_range().start(), operand.text_range().start());
        if self
            .holder
            .current_annotation_session()
            .is_in_annotated_tree(o)
            && let Some(fix) = o.containing_file(db).and_then(|file| {
                SubstituteTextFix::replace(
                    db,
                    RsBundle::message("intention.name.replace.with2", &[&replacement.trim_end()]),
                    &file,
                    operator_range,
                    replacement.to_owned(),
                )
            })
        {
            fixes.push(boxed(fix));
        }
        self.create_error_annotation(
            &SyntaxElement::Node(o.syntax(db)),
            RsBundle::message(message, &[]),
            fixes,
        );
    }

    fn check_binary(&mut self, o: &PsiNode<RsBinaryExpr>) {
        let db = self.db;
        let Some(expr) = o.cast::<RsExpr>() else {
            return;
        };
        if is_comparison_binary_expr(db, Some(&expr))
            && (is_comparison_binary_expr(db, o.left(db).as_ref())
                || is_comparison_binary_expr(db, o.right(db).as_ref()))
        {
            let fixes = AddTurbofishFix::for_binary(db, o)
                .map(|fix| Box::new(fix) as Box<dyn LocalQuickFix>)
                .into_iter()
                .collect();
            self.create_error_annotation(
                &node_element(o, db),
                RsBundle::message(
                    "inspection.message.chained.comparison.operator.require.parentheses",
                    &[],
                ),
                fixes,
            );
        }
    }

    fn check_type_argument_list(&mut self, args: &PsiNode<RsTypeArgumentList>) {
        let db = self.db;
        self.check_redundant_colon_colon(&args.syntax(db));
        let exprs: Vec<PsiNode<RsExpr>> =
            args.syntax_node(db).expr_list().map(PsiNode::new).collect();
        self.check_const_arguments(&exprs);
    }

    fn check_value_parameter_list(&mut self, args: &PsiNode<RsValueParameterList>) {
        self.check_redundant_colon_colon(&args.syntax(self.db));
    }

    /// `::` of `Fn::(i32) -> i32` and `Vec::<i32>` is redundant in types. The former is an
    /// `RsValueParameterList`, the latter an `RsTypeArgumentList`.
    fn check_redundant_colon_colon(&mut self, args: &SyntaxNode) {
        let Some(coloncolon) = child_token(args, SyntaxKind::COLONCOLON) else {
            return;
        };
        if !is_type_part(args) {
            return;
        }
        let element = SyntaxElement::Token(coloncolon);
        let fix = boxed(RemoveElementFix::with_element_text(element.clone()));
        let range = element.text_range();
        if let Some(builder) = self.annotate(
            &element,
            range,
            HighlightSeverity::WeakWarning,
            Some(RsBundle::message("inspection.message.redundant", &[])),
            vec![fix],
        ) {
            builder
                .highlight_type(ProblemHighlightType::LikeUnusedSymbol)
                .create();
        }
    }

    fn check_value_argument_list(&mut self, args: &PsiNode<RsValueArgumentList>) {
        let db = self.db;
        let Some(FunctionCallContext {
            expected_parameter_count: expected_count,
            function_type,
            function,
        }) = RsErrorAnnotatorRsValueArgumentListExt::get_function_call_context(args, db)
        else {
            return;
        };

        let node = args.syntax_node(db);
        let exprs: Vec<RsExpr> = node.expr_list().collect();
        let real_count = exprs.len();
        let fixes: Vec<Arc<dyn LocalQuickFix>> = match &function {
            Some(function) => ChangeFunctionSignatureFix::create_if_compatible(db, args, function)
                .into_iter()
                .map(|it| Arc::new(it) as Arc<dyn LocalQuickFix>)
                .collect(),
            None => Vec::new(),
        };
        let with_range = |fix: Arc<dyn LocalQuickFix>| {
            QuickFixWithRange::new(
                FixDescriptor::Ide(IdeFix(Arc::new(SharedFix(fix)))),
                Some(args.text_range()),
            )
        };

        if real_count < expected_count {
            let fixes_with_range =
                std::iter::once(Arc::new(FillFunctionArgumentsFix::new(args.upcast()))
                    as Arc<dyn LocalQuickFix>)
                .chain(fixes.iter().cloned())
                .map(with_range)
                .collect();
            let element = node
                .rparen()
                .map_or_else(|| args.node_key(), |it| token_key(&it));
            self.add(RsDiagnostic::new(
                element,
                RsDiagnosticKind::IncorrectFunctionArgumentCountError {
                    expected_count,
                    real_count,
                    function_type,
                    fixes: fixes_with_range,
                },
            ));
        } else if !function_type.variadic() && real_count > expected_count {
            let extra_args = &exprs[expected_count..];
            let fixes_with_range = std::iter::once(Arc::new(
                RemoveRedundantFunctionArgumentsFix::new(args.clone(), expected_count),
            ) as Arc<dyn LocalQuickFix>)
            .chain(fixes.iter().cloned())
            .map(with_range)
            .collect();
            let element = extra_args
                .first()
                .map_or_else(|| args.node_key(), |it| it.syntax().node_key());
            let end_element = if extra_args.len() <= 1 {
                None
            } else {
                extra_args.last().map(|it| it.syntax().node_key())
            };
            self.add(RsDiagnostic::with_end_element(
                element,
                end_element,
                RsDiagnosticKind::IncorrectFunctionArgumentCountError {
                    expected_count,
                    real_count,
                    function_type,
                    fixes: fixes_with_range,
                },
            ));
        }

        if real_count == expected_count && !fixes.is_empty() {
            let element = node_element(args, db);
            let range = element.text_range();
            let fixes = fixes.into_iter().map(|it| boxed(SharedFix(it))).collect();
            if let Some(builder) =
                self.annotate(&element, range, HighlightSeverity::Error, None, fixes)
            {
                builder
                    .highlight_type(ProblemHighlightType::Information)
                    .create();
            }
        }
    }

    fn check_condition(&mut self, element: &PsiNode<RsCondition>) {
        let db = self.db;
        let Some(RsExpr::LetExpr(let_expr)) = element.syntax_node(db).expr() else {
            return;
        };
        let Some(RsPat::OrPat(or_pat)) = let_expr.pat() else {
            return;
        };
        let pats: Vec<RsPat> = or_pat.pat_list().collect();
        let (Some(first), Some(last)) = (pats.first(), pats.last()) else {
            return;
        };
        self.check_feature_range(
            CompilerFeature::if_while_or_patterns(),
            SyntaxElement::Node(first.syntax().clone()),
            Some(SyntaxElement::Node(last.syntax().clone())),
            RsBundle::message(
                "inspection.message.multiple.patterns.in.if.let.while.let.are.unstable",
                &[],
            ),
            Vec::new(),
        );
    }

    fn check_let_expr(&mut self, element: &PsiNode<RsLetExpr>) {
        let db = self.db;
        let parent = element.parent(db);
        if !is_kind(parent.as_ref(), SyntaxKind::CONDITION)
            && !is_kind(parent.as_ref(), SyntaxKind::MATCH_ARM_GUARD)
        {
            let let_chains = if is_let_chain_operand(element.syntax(db))
                && element.is_at_least_edition_2024(db)
            {
                CompilerFeature::let_chains_edition_2024()
            } else {
                CompilerFeature::let_chains()
            };
            self.check_feature_range(
                let_chains,
                node_element(element, db),
                None,
                RsBundle::message(
                    "inspection.message.let.expressions.in.this.position.are.unstable",
                    &[],
                ),
                Vec::new(),
            );
        }

        if let Some(pat) = element.syntax_node(db).pat().map(PsiNode::new)
            && pat.is_irrefutable(db)
        {
            self.check_feature(
                CompilerFeature::irrefutable_let_patterns(),
                node_element(&pat, db),
                &RsBundle::message("irrefutable.let.pattern", &[]),
            );
        }
    }

    fn check_constant(&mut self, element: &PsiNode<RsConstant>) {
        if let Some(owner) = AnyRsInferenceContextOwner::from_psi_node(element.upcast()) {
            self.collect_diagnostics(&owner);
        }
        self.check_duplicates_in_context(element);
    }

    fn check_function(&mut self, function: &PsiNode<RsFunction>) {
        let db = self.db;
        if let Some(owner) = AnyRsInferenceContextOwner::from_psi_node(function.upcast()) {
            self.collect_diagnostics(&owner);
        }
        self.check_duplicates_in_context(function);
        self.check_types_are_sized(function);
        self.check_empty_function_return_type(function);
        self.check_recursive_async_function(function);

        for attr in function.inner_attr_list(db) {
            self.check_start_attribute(&AnyRsAttr::from(attr));
        }
        for attr in function.outer_attr_list(db) {
            self.check_start_attribute(&AnyRsAttr::from(attr));
        }
    }

    fn collect_diagnostics(&mut self, element: &AnyRsInferenceContextOwner) {
        let inference = self_inference_result(self.db, element);
        for diagnostic in &inference.diagnostics {
            if diagnostic.inspection_class() == RsDiagnosticInspectionClass::RsErrorAnnotator {
                self.add(diagnostic.clone());
            }
        }
    }

    fn check_attr(&mut self, attr: &AnyRsAttr) {
        self.check_derive_attribute(attr);
        self.check_inline_attr(attr);

        let owner = attr.owner(self.db);
        if !matches!(owner, Some(AnyRsDocAndAttributeOwner::Function(_))) {
            self.check_start_attribute(attr);
        }
    }

    fn check_derive_attribute(&mut self, attr: &AnyRsAttr) {
        let db = self.db;
        if !is_builtin_with_name(db, attr, "derive") {
            return;
        }

        let owner_is_adt = attr
            .owner(db)
            .is_some_and(|it| AnyRsStructOrEnumItemElement::from_psi_node(it.psi()).is_some());
        if owner_is_adt {
            self.check_impl_both_copy_and_drop_for_attr(attr);
        } else {
            self.add(RsDiagnostic::new(
                attr.node_key(),
                RsDiagnosticKind::DeriveAttrUnsupportedItem {
                    element: attr.psi(),
                },
            ));
        }
    }

    /// E0132: Invalid `start` attribute
    fn check_start_attribute(&mut self, attr: &AnyRsAttr) {
        let db = self.db;
        let Some(meta_item) = attr.meta_item(db) else {
            return;
        };
        if meta_item.name(db).as_deref() != Some("start") {
            return;
        }

        self.check_feature(
            CompilerFeature::start(),
            node_element(&meta_item, db),
            &RsBundle::message("start.function", &[]),
        );

        match attr.owner(db) {
            Some(AnyRsDocAndAttributeOwner::Function(owner)) => {
                let identifier_key = owner
                    .syntax_node(db)
                    .identifier()
                    .map_or_else(|| owner.node_key(), |it| token_key(&it));
                // Check if the signature matches `fn(isize, *const *const u8) -> isize`
                let params = owner.value_parameters(db);
                if !is_isize(&owner.norm_return_type(db)) {
                    let element = owner
                        .ret_type(db)
                        .and_then(|it| it.type_reference(db))
                        .map_or(identifier_key, |it| it.node_key());
                    self.add(RsDiagnostic::new(
                        element,
                        RsDiagnosticKind::InvalidStartAttrError(
                            InvalidStartAttrError::ReturnMismatch,
                        ),
                    ));
                }
                if params.len() != 2 {
                    self.add(RsDiagnostic::new(
                        identifier_key,
                        RsDiagnosticKind::InvalidStartAttrError(
                            InvalidStartAttrError::InvalidParam { num: -1 },
                        ),
                    ));
                    // Specific parameter types are not checked if the parameter count is
                    // invalid, so that the user is not overloaded with errors
                    return;
                }
                let first_type = params[0].type_reference(db);
                if !first_type
                    .as_ref()
                    .is_some_and(|it| is_isize(&it.norm_type(db)))
                {
                    let element =
                        first_type.map_or_else(|| params[0].node_key(), |it| it.node_key());
                    self.add(RsDiagnostic::new(
                        element,
                        RsDiagnosticKind::InvalidStartAttrError(
                            InvalidStartAttrError::InvalidParam { num: 0 },
                        ),
                    ));
                }
                let expected_second = Ty::from(TyPointer::new(
                    Ty::from(TyPointer::new(
                        Ty::integer(TyInteger::U8),
                        Mutability::Immutable,
                    )),
                    Mutability::Immutable,
                ));
                if let Some(second_type) = params[1].type_reference(db)
                    && !second_type
                        .norm_type(db)
                        .is_equivalent_to(Some(&expected_second))
                {
                    self.add(RsDiagnostic::new(
                        second_type.node_key(),
                        RsDiagnosticKind::InvalidStartAttrError(
                            InvalidStartAttrError::InvalidParam { num: 1 },
                        ),
                    ));
                }
            }
            _ => {
                let element = meta_item
                    .path(db)
                    .and_then(|it| it.reference_name_element(db))
                    .map_or_else(|| meta_item.node_key(), |it| token_key(&it));
                self.add(RsDiagnostic::new(
                    element,
                    RsDiagnosticKind::InvalidStartAttrError(InvalidStartAttrError::InvalidOwner),
                ));
            }
        }
    }

    /// E0518: Inline attribute is allowed only on functions
    fn check_inline_attr(&mut self, attr: &AnyRsAttr) {
        let db = self.db;
        let Some(meta_item) = attr.meta_item(db) else {
            return;
        };
        if meta_item.name(db).as_deref() != Some("inline") {
            return;
        }

        let owner = attr.owner(db);
        if !matches!(
            owner,
            Some(AnyRsDocAndAttributeOwner::Function(_) | AnyRsDocAndAttributeOwner::LambdaExpr(_))
        ) {
            let element = meta_item
                .path(db)
                .and_then(|it| it.reference_name_element(db))
                .map_or_else(|| meta_item.node_key(), |it| token_key(&it));
            self.add(RsDiagnostic::new(
                element,
                RsDiagnosticKind::IncorrectlyPlacedInlineAttr { attr: attr.psi() },
            ));
        }
    }

    fn check_ret_expr(&mut self, ret: &PsiNode<RsRetExpr>) {
        let db = self.db;
        if ret.expr(db).is_some() {
            return;
        }
        let owner = ret.ancestors(db).find(|it| {
            AnyRsFunctionOrLambda::can_cast(it.raw_kind())
                || it.cast::<RsBlockExpr>().is_some_and(|it| it.is_async(db))
        });
        let Some(function) = owner.and_then(|it| it.cast::<RsFunction>()) else {
            return;
        };
        let Some(ret_type) = function
            .ret_type(db)
            .and_then(|it| it.type_reference(db))
            .map(|it| it.norm_type(db))
        else {
            return;
        };
        if ret_type.is_unit() {
            return;
        }
        self.add(RsDiagnostic::new(
            ret.node_key(),
            RsDiagnosticKind::ReturnMustHaveValueError,
        ));
    }

    fn check_extern_crate(&mut self, extern_crate: &PsiNode<RsExternCrateItem>) {
        if self.check_extern_crate_self(extern_crate) {
            return;
        }
        self.check_duplicate_extern_crate(extern_crate);
    }

    fn check_extern_crate_self(&mut self, extern_crate: &PsiNode<RsExternCrateItem>) -> bool {
        let db = self.db;
        let node = extern_crate.syntax_node(db);
        if node.self_().is_none() {
            return false;
        }
        self.check_feature(
            CompilerFeature::extern_crate_self(),
            node_element(extern_crate, db),
            &RsBundle::message("extern.crate.self", &[]),
        );
        if node.alias().is_none() {
            // rustc reports "`extern crate self;` requires renaming", which is quite unclear
            self.create_error_annotation(
                &node_element(extern_crate, db),
                RsBundle::message("inspection.message.extern.crate.self.requires.as.name", &[]),
                Vec::new(),
            );
        }
        true
    }

    fn check_duplicate_extern_crate(&mut self, extern_crate: &PsiNode<RsExternCrateItem>) {
        let Some(scope) = extern_crate.parent(self.db) else {
            return;
        };
        let duplicates_map = self.duplicates_by_namespace(&scope, false);
        let Some(info) = duplicates_map.get(&AnyRsElement::from(extern_crate.clone())) else {
            return;
        };
        let key = extern_crate.node_key();
        let other_duplicates = info.elements.iter().filter(|it| it.node_key() != key);
        let error_code = if other_duplicates
            .clone()
            .any(|it| it.kind() == SyntaxKind::EXTERN_CRATE_ITEM)
        {
            RsErrorCode::E0259
        } else if other_duplicates
            .clone()
            .any(|it| it.kind() == SyntaxKind::USE_SPECK)
        {
            RsErrorCode::E0254
        } else {
            RsErrorCode::E0260
        };
        self.add(RsDiagnostic::duplicate_definition_error(
            key,
            info.namespace,
            info.name.clone(),
            &scope,
            error_code,
        ));
    }

    fn check_polybound(&mut self, o: &PsiNode<RsPolybound>) {
        let db = self.db;
        let has_lifetime_bound = o
            .bound(db)
            .is_some_and(|bound| bound.syntax_node(db).lifetime().is_some());
        if o.syntax_node(db).lparen().is_some() && has_lifetime_bound {
            self.create_error_annotation(
                &node_element(o, db),
                RsBundle::message(
                    "inspection.message.parenthesized.lifetime.bounds.are.not.supported",
                    &[],
                ),
                Vec::new(),
            );
        }
    }

    fn check_tilde_const(&mut self, o: &PsiNode<RsTildeConst>) {
        let db = self.db;
        self.check_feature(
            CompilerFeature::const_trait_impl(),
            node_element(o, db),
            &RsBundle::message("const.trait.impls", &[]),
        );
        self.check_feature(
            CompilerFeature::const_fn_trait_bound(),
            node_element(o, db),
            &RsBundle::message("const.fn.trait.bound", &[]),
        );
    }

    fn check_block_expr(&mut self, expr: &PsiNode<RsBlockExpr>) {
        let db = self.db;
        let node = expr.syntax_node(db);
        if let Some(label) = node.label_decl() {
            self.check_feature(
                CompilerFeature::label_break_value(),
                SyntaxElement::Node(label.syntax().clone()),
                &RsBundle::message("label.on.block", &[]),
            );
        }

        if let Some(const_) = node.const_() {
            let in_pattern = expr
                .parent(db)
                .is_some_and(|it| RsPat::can_cast(it.raw_kind()));
            if in_pattern {
                self.check_feature(
                    CompilerFeature::inline_const_pat(),
                    SyntaxElement::Token(const_),
                    &RsBundle::message("inline.const.pat", &[]),
                );
            } else {
                self.check_feature(
                    CompilerFeature::inline_const(),
                    SyntaxElement::Token(const_),
                    &RsBundle::message("inline.const", &[]),
                );
            }
        }
    }

    /// E0586: inclusive range with no end
    fn check_range_expr(&mut self, range: &PsiNode<RsRangeExpr>) {
        let db = self.db;
        let node = range.syntax_node(db);
        if let Some(dotdotdot) = node.dotdotdot() {
            // rustc has no error code for this ("error: unexpected token: `...`")
            self.create_error_annotation(
                &SyntaxElement::Token(dotdotdot),
                RsBundle::message(
                    "inspection.message.syntax.deprecated.use.for.exclusive.range.or.for.inclusive.range",
                    &[],
                ),
                Vec::new(),
            );
            return;
        }
        let Some(op) = node.dotdoteq() else {
            return;
        };
        if range.end(db).is_none() {
            self.add(RsDiagnostic::new(
                token_key(&op),
                RsDiagnosticKind::InclusiveRangeWithNoEndError,
            ));
        }
    }

    fn check_lit_expr(&mut self, expr: &PsiNode<RsLitExpr>) {
        let db = self.db;
        let kind = expr
            .syntax(db)
            .children_with_tokens()
            .filter_map(SyntaxElement::into_token)
            .find_map(|token| RsLiteralKind::from_syntax_token(&token));
        if let Some(RsLiteralKind {
            kind: RsLiteralKindKind::String { is_c_str: true, .. },
            ..
        }) = kind
        {
            self.check_feature(
                CompilerFeature::c_str_literal(),
                node_element(expr, db),
                &RsBundle::message("c.str.literals", &[]),
            );
        }
    }

    fn check_lambda_expr(&mut self, expr: &PsiNode<RsLambdaExpr>) {
        let Some(const_) = expr.syntax_node(self.db).const_() else {
            return;
        };
        self.check_feature(
            CompilerFeature::const_closures(),
            SyntaxElement::Token(const_),
            &RsBundle::message("const.closures", &[]),
        );
    }

    fn check_break_expr(&mut self, expr: &PsiNode<RsBreakExpr>) {
        let break_ = expr.syntax_node(self.db).break_();
        self.check_label_reference_owner(expr, break_);
        self.check_label_ref_owner_placement_correctness(expr);
    }

    fn check_cont_expr(&mut self, expr: &PsiNode<RsContExpr>) {
        let continue_ = expr.syntax_node(self.db).continue_();
        self.check_label_reference_owner(expr, continue_);
        self.check_label_ref_owner_placement_correctness(expr);
    }

    /// Reports `break` and `continue` without a label inside a labeled block. `keyword` is the
    /// keyword of the expression.
    fn check_label_reference_owner(
        &mut self,
        expr: &impl RsLabelReferenceOwner,
        keyword: Option<SyntaxToken>,
    ) {
        let db = self.db;
        if expr.label(db).is_some() {
            return;
        }
        let Some(AnyRsLabeledExpression::BlockExpr(block)) =
            expr.ancestors_of_type::<AnyRsLabeledExpression>(db).next()
        else {
            return;
        };
        if block.label_decl(db).is_some() {
            let Some(keyword) = keyword else {
                return;
            };
            self.add(RsDiagnostic::new(
                token_key(&keyword),
                RsDiagnosticKind::UnlabeledControlFlowExpr,
            ));
        }
    }

    /// Detects E0267, E0268: `break` or `continue` used outside of a loop
    fn check_label_ref_owner_placement_correctness(&mut self, expr: &impl RsLabelReferenceOwner) {
        let db = self.db;
        let operator = token_key(&expr.operator(db));
        for ancestor in expr.ancestors(db) {
            // Inside a loop, all is good
            if AnyRsLooplikeExpr::can_cast(ancestor.raw_kind()) {
                return;
            }
            // `let x = 'foo: { break 'foo 1; };` is allowed (without the `'foo` label it would
            // be invalid)
            if ancestor
                .cast::<RsBlockExpr>()
                .is_some_and(|it| it.syntax_node(db).label_decl().is_some())
            {
                return;
            }
            // Reached the function definition: can't be in a loop
            if has_kind(&ancestor, SyntaxKind::FUNCTION) {
                break;
            }
            if has_kind(&ancestor, SyntaxKind::LAMBDA_EXPR) {
                self.add(RsDiagnostic::new(
                    operator,
                    RsDiagnosticKind::LoopOnlyKeywordUsedInClosureError,
                ));
                return;
            }
        }
        // Not inside a loop
        self.add(RsDiagnostic::new(
            operator,
            RsDiagnosticKind::LoopOnlyKeywordUsedOutsideOfLoopError,
        ));
    }

    fn check_array_type(&mut self, o: &PsiNode<RsArrayType>) {
        let db = self.db;
        if let Some(owner) = AnyRsInferenceContextOwner::from_psi_node(o.upcast()) {
            self.collect_diagnostics(&owner);
        }
        if let Some(size_expr) = o.expr(db)
            && o.array_size(db).is_none()
        {
            self.check_array_size_expr(&size_expr);
        }
    }

    fn check_array_expr(&mut self, o: &PsiNode<RsArrayExpr>) {
        if let Some(size_expr) = o.size_expr(self.db) {
            self.check_array_size_expr(&size_expr);
        }
    }

    fn check_array_size_expr(&mut self, size_expr: &PsiNode<RsExpr>) {
        let db = self.db;
        for path_expr in size_expr.descendants_of_type_or_self::<PsiNode<RsPathExpr>>(db) {
            let Some(resolved) = path_expr
                .path(db)
                .and_then(|it| it.reference(db))
                .and_then(|it| it.resolve(db))
            else {
                continue;
            };
            let is_const = match resolved.kind() {
                SyntaxKind::CONSTANT | SyntaxKind::CONST_PARAMETER => true,
                SyntaxKind::FUNCTION => resolved
                    .cast::<PsiNode<RsFunction>>()
                    .is_some_and(|it| it.is_const(db)),
                _ => false,
            };
            if is_const {
                continue;
            }
            let kind = if resolved.kind() == SyntaxKind::PAT_BINDING {
                RsDiagnosticKind::NonConstantValueInConstantError
            } else {
                RsDiagnosticKind::NonConstantCallInConstantError
            };
            self.add(RsDiagnostic::new(path_expr.node_key(), kind));
        }
    }

    fn check_extern_abi(&mut self, abi: &PsiNode<RsExternAbi>) {
        let db = self.db;
        let Some(lit_expr) = abi.syntax_node(db).lit_expr().map(PsiNode::new) else {
            return;
        };
        let Some(abi_name) = lit_expr.string_value(db) else {
            return;
        };
        match SUPPORTED_CALLING_CONVENTIONS.get(abi_name.as_str()) {
            Some(None) => {}
            Some(Some(feature))
                if feature.availability(db, &lit_expr) != FeatureAvailability::Removed =>
            {
                self.check_feature(
                    feature,
                    node_element(&lit_expr, db),
                    &RsBundle::message("0.abi", &[&abi_name]),
                )
            }
            _ => self.add(RsDiagnostic::new(
                lit_expr.node_key(),
                RsDiagnosticKind::InvalidAbi {
                    element: lit_expr.clone(),
                    abi_name: abi_name.into(),
                },
            )),
        }
    }

    fn check_field_lookup(&mut self, field: &PsiNode<RsFieldLookup>) {
        if field.is_async(self.db) {
            self.check_is_async_context(field);
        }
    }

    fn check_is_async_context(&mut self, element: &PsiNode<RsFieldLookup>) {
        let db = self.db;
        if element.is_in_async_context(db) {
            return;
        }
        let Some(function) = element.ancestor_strict::<AnyRsFunctionOrLambda>(db) else {
            return;
        };
        let fix = match &function {
            AnyRsFunctionOrLambda::Function(function)
                if !RsFunctionExt::is_async(function, db) && function.is_main(db) =>
            {
                Some(ide_fix(AddTokioMainFix::new(function.clone())))
            }
            _ if !returns_future(db, &function) => Some(ide_fix(MakeAsyncFix::new(function))),
            _ => None,
        };
        self.add(RsDiagnostic::new(
            element.node_key(),
            RsDiagnosticKind::AwaitOutsideAsyncContext { fix },
        ));
    }

    fn check_param_attrs(&mut self, o: &AnyRsOuterAttributeOwner) {
        let db = self.db;
        let outer_attrs = o.outer_attr_list(db);
        let (Some(start_element), Some(end_element)) = (outer_attrs.first(), outer_attrs.last())
        else {
            return;
        };
        let message = RsBundle::message(
            "inspection.message.attributes.on.function.parameters.experimental",
            &[],
        );
        let feature = CompilerFeature::param_attrs();
        let fixes = match feature.availability(db, start_element) {
            FeatureAvailability::NotAvailable => Vec::new(),
            FeatureAvailability::CanBeAdded => {
                vec![feature.add_feature_fix(start_element.node_key())]
            }
            _ => return,
        };
        self.add(RsDiagnostic::with_end_element(
            start_element.node_key(),
            Some(end_element.node_key()),
            RsDiagnosticKind::ExperimentalFeature { message, fixes },
        ));
    }

    fn check_const_generics(&mut self, const_parameter: &PsiNode<RsConstParameter>) {
        let db = self.db;
        self.check_feature(
            CompilerFeature::min_const_generics(),
            node_element(const_parameter, db),
            &RsBundle::message("min.const.generics", &[]),
        );
        let default = const_parameter.expr(db);
        self.check_const_generics_defaults(default.as_ref());
        self.check_const_arguments(default.as_slice());

        let Some(type_reference) = const_parameter.type_reference(db) else {
            return;
        };
        // Associated type projections can't be used as a const parameter type yet, so the raw
        // type is fine here
        let ty = type_reference.raw_type(db);
        if !matches!(
            ty.kind(),
            TyKind::Integer(..) | TyKind::Bool(_) | TyKind::Char(_)
        ) {
            self.check_feature(
                CompilerFeature::adt_const_params(),
                node_element(&type_reference, db),
                &RsBundle::message("adt.const.params", &[]),
            );
        }

        let lookup = ImplLookup::relative_to(db, const_parameter);
        if ProcMacroApplicationService::is_fully_enabled()
            && (lookup.is_partial_eq(&ty, &ty).is_false() || lookup.is_eq(&ty).is_false())
        {
            self.add(RsDiagnostic::new(
                type_reference.node_key(),
                RsDiagnosticKind::NonStructuralMatchTypeAsConstGenericParameter {
                    type_name: ty.short_presentable_text(db).into(),
                },
            ));
        }
    }

    fn check_const_generics_defaults(&mut self, default: Option<&PsiNode<RsExpr>>) {
        let db = self.db;
        let Some(default) = default else {
            return;
        };
        self.check_feature(
            CompilerFeature::const_generics_defaults(),
            node_element(default, db),
            &RsBundle::message("const.generics.defaults", &[]),
        );
        match default.ancestor_strict::<AnyRsGenericDeclaration>(db) {
            None
            | Some(
                AnyRsGenericDeclaration::StructItem(_)
                | AnyRsGenericDeclaration::EnumItem(_)
                | AnyRsGenericDeclaration::TypeAlias(_)
                | AnyRsGenericDeclaration::TraitItem(_),
            ) => {}
            Some(_) => self.add(RsDiagnostic::new(
                default.node_key(),
                RsDiagnosticKind::DefaultsConstGenericNotAllowed {
                    expr: default.clone(),
                },
            )),
        }
    }

    fn check_const_arguments(&mut self, args: &[PsiNode<RsExpr>]) {
        let db = self.db;
        for expr in args {
            let ok = match expr.kind() {
                SyntaxKind::LIT_EXPR | SyntaxKind::BLOCK_EXPR => true,
                SyntaxKind::PATH_EXPR => expr
                    .cast::<RsPathExpr>()
                    .and_then(|it| it.path(db))
                    .is_some_and(|path| !path.has_colon_colon(db)),
                SyntaxKind::UNARY_EXPR => expr.cast::<RsUnaryExpr>().is_some_and(|unary| {
                    unary.syntax_node(db).minus().is_some()
                        && unary.expr(db).is_some_and(|it| it.type_(db).is_numeric())
                }),
                _ => false,
            };

            if !ok {
                self.add(RsDiagnostic::new(
                    expr.node_key(),
                    RsDiagnosticKind::InvalidConstGenericArgument { expr: expr.clone() },
                ));
            }
        }
    }

    fn check_types_are_sized(&mut self, function: &PsiNode<RsFunction>) {
        let db = self.db;
        let arguments = function
            .value_parameter_list(db)
            .map(|it| it.value_parameter_list(db))
            .unwrap_or_default();
        let ret_type = function.ret_type(db);
        if arguments.is_empty() && ret_type.is_none() {
            return;
        }

        let in_abstract_trait_method =
            matches!(function.owner(db), RsAbstractableOwner::Trait(_)) && function.is_abstract(db);
        let lookup = ImplLookup::relative_to(db, function);
        // `?Sized` type parameter types in abstract trait methods are not an error
        let is_error = |ty: &Ty| !lookup.is_sized(ty) && !in_abstract_trait_method;

        let type_references = arguments
            .iter()
            .filter_map(|it| it.type_reference(db))
            .chain(ret_type.and_then(|it| it.type_reference(db)));
        for type_reference in type_references {
            let ty = type_reference.norm_type(db);
            if is_error(&ty) {
                self.add(RsDiagnostic::new(
                    type_reference.node_key(),
                    RsDiagnosticKind::SizedTraitIsNotImplemented {
                        element: type_reference.clone(),
                        ty,
                    },
                ));
            }
        }
    }

    fn check_empty_function_return_type(&mut self, function: &PsiNode<RsFunction>) {
        let db = self.db;
        let Some(block) = function.block(db) else {
            return;
        };
        let Some(rbrace) = block.syntax_node(db).rbrace() else {
            return;
        };
        let return_type = function.norm_return_type(db);
        if matches!(
            return_type.kind(),
            TyKind::Infer(TyInfer::TyVar(_)) | TyKind::Unit(_) | TyKind::Anon(_)
        ) || return_type.contains_ty_of_class(Ty::is_unknown)
        {
            return;
        }

        let stmts_and_tail = block.expanded_stmts_and_tail_expr(db);
        let (stmts, expr) = &*stmts_and_tail;
        if stmts.is_empty() && expr.is_none() {
            let error = TypeError::new(db, &block, return_type, Ty::unit());
            self.add(RsDiagnostic::new(
                token_key(&rbrace),
                RsDiagnosticKind::TypeError(error),
            ));
        }
    }

    fn check_recursive_async_function(&mut self, function: &PsiNode<RsFunction>) {
        let db = self.db;
        if !RsFunctionExt::is_async(function, db) {
            return;
        }
        let function_key = function.node_key();
        let recursive_calls: Vec<PsiNode<RsFieldLookup>> = function
            .descendants_of_type::<PsiNode<RsFieldLookup>>(db)
            .into_iter()
            .filter(|it| {
                if !it.is_async(db) {
                    return false;
                }
                let Some(dot_expr) = it.parent(db).and_then(|it| it.cast::<RsDotExpr>()) else {
                    return false;
                };
                let Some(path) = dot_expr
                    .expr(db)
                    .and_then(|it| it.cast::<RsCallExpr>())
                    .and_then(|it| it.expr(db))
                    .and_then(|it| it.cast::<RsPathExpr>())
                    .and_then(|it| it.path(db))
                else {
                    return false;
                };
                !path.has_colon_colon(db)
                    && path
                        .reference(db)
                        .and_then(|it| it.resolve(db))
                        .is_some_and(|it| it.node_key() == function_key)
                    && dot_expr
                        .ancestor_strict::<AnyRsFunctionOrLambda>(db)
                        .is_some_and(|it| it.node_key() == function_key)
            })
            .collect();
        if recursive_calls.is_empty() || has_async_recursion_proc_macro(db, function) {
            return;
        }
        let fix = AddAsyncRecursionAttributeFix::create_if_compatible(db, function).map(ide_fix);
        for recursive_call in recursive_calls {
            self.add(RsDiagnostic::new(
                recursive_call.node_key(),
                RsDiagnosticKind::RecursiveAsyncFunction { fix: fix.clone() },
            ));
        }
    }

    // Duplicates

    fn check_duplicates_in_context<T: RsNameIdentifierOwner>(&mut self, element: &T) {
        let scope = element.context(self.db);
        self.check_duplicates(element, scope, false);
    }

    fn check_duplicates<T: RsNameIdentifierOwner>(
        &mut self,
        element: &T,
        scope: Option<PsiNode<RsNode>>,
        recursively: bool,
    ) {
        let db = self.db;
        let Some(scope) = scope else {
            return;
        };
        if element.is_cfg_unknown(db) {
            return;
        }
        let owner = if has_kind(&scope, SyntaxKind::MEMBERS) {
            match scope.parent(db) {
                Some(parent) => parent,
                None => return,
            }
        } else {
            scope.clone()
        };
        let duplicates_map = self.duplicates_by_namespace(&scope, recursively);
        let Some(element_key) = AnyRsElement::from_psi_node(element.psi()) else {
            return;
        };
        let Some(info) = duplicates_map.get(&element_key) else {
            return;
        };
        let name = info.name.clone();

        let identifier = element
            .name_identifier(db)
            .map_or_else(|| element.node_key(), |it| token_key(&it));
        let diagnostic = match element.kind() {
            SyntaxKind::NAMED_FIELD_DECL => RsDiagnostic::new(
                identifier,
                RsDiagnosticKind::DuplicateFieldError { field_name: name },
            ),
            SyntaxKind::ENUM_VARIANT => RsDiagnostic::duplicate_definition_error(
                identifier,
                Namespace::Types,
                name,
                &owner,
                RsErrorCode::E0428,
            ),
            SyntaxKind::LIFETIME_PARAMETER
            | SyntaxKind::TYPE_PARAMETER
            | SyntaxKind::CONST_PARAMETER => RsDiagnostic::new(
                identifier,
                RsDiagnosticKind::DuplicateGenericParameterError {
                    generic_param_name: name,
                },
            ),
            SyntaxKind::PAT_BINDING if has_kind(&owner, SyntaxKind::VALUE_PARAMETER_LIST) => {
                let parent = owner.parent(db).and_then(|it| it.cast::<RsFunction>());
                // Reported by RsDuplicatedTraitMethodBindingInspection
                if let Some(parent) = parent
                    && matches!(parent.owner(db), RsAbstractableOwner::Trait(_))
                    && parent.is_abstract(db)
                {
                    return;
                }
                RsDiagnostic::new(
                    identifier,
                    RsDiagnosticKind::DuplicateBindingError { field_name: name },
                )
            }
            _ if has_kind(&owner, SyntaxKind::IMPL_ITEM) => RsDiagnostic::new(
                identifier,
                RsDiagnosticKind::DuplicateAssociatedItemError { field_name: name },
            ),
            _ => {
                let mut other_duplicates = info
                    .elements
                    .iter()
                    .filter(|it| **it != element_key)
                    .map(|it| it.kind());
                let error_code = if other_duplicates.clone().all(|kind| {
                    kind != SyntaxKind::USE_SPECK && kind != SyntaxKind::EXTERN_CRATE_ITEM
                }) {
                    RsErrorCode::E0428
                } else if other_duplicates.any(|kind| kind == SyntaxKind::USE_SPECK) {
                    RsErrorCode::E0255
                } else {
                    RsErrorCode::E0260
                };
                RsDiagnostic::duplicate_definition_error(
                    identifier,
                    info.namespace,
                    name,
                    &owner,
                    error_code,
                )
            }
        };
        self.add(diagnostic);
    }

    /// The elements of `owner` defined more than once in a namespace, cached in the annotation
    /// session.
    fn duplicates_by_namespace(
        &self,
        owner: &PsiNode<RsNode>,
        recursively: bool,
    ) -> Arc<DuplicatesMap> {
        let db = self.db;
        if is_kind(owner.parent(db).as_ref(), SyntaxKind::FN_POINTER_TYPE) {
            return Arc::default();
        }

        let file_map = self
            .holder
            .current_annotation_session()
            .user_data
            .get_or_insert_with(&DUPLICATES_BY_SCOPE, || Mutex::new(FxHashMap::default()));
        let owner_key = owner.node_key();
        if let Some(duplicates) = file_map.lock().get(&owner_key) {
            return duplicates.clone();
        }

        let mut items_all: BTreeMap<Namespace, IndexMap<SmolStr, Vec<AnyRsElement>>> =
            BTreeMap::new();
        let mut add_item = |item: AnyRsElement, namespaces: Namespaces, name: SmolStr| {
            if !item.exists_after_expansion(db) || item.is_cfg_unknown(db) {
                return;
            }
            for namespace in namespaces.namespaces() {
                items_all
                    .entry(namespace)
                    .or_default()
                    .entry(name.clone())
                    .or_default()
                    .push(item.clone());
            }
        };

        if let Some(items_owner) = AnyRsItemsOwner::from_psi_node(owner.clone()) {
            let expanded_items = items_owner.expanded_items_cached(db);
            for import in &expanded_items.imports {
                let Some(use_speck) = import.use_speck(db) else {
                    continue;
                };
                let mut leaf_specks = Vec::new();
                use_speck.for_each_leaf_speck(db, &mut |speck| leaf_specks.push(speck));
                for speck in leaf_specks {
                    if speck.is_star_import(db) {
                        continue;
                    }
                    let Some(name_in_scope) = speck.name_in_scope(db).filter(|it| it != "_") else {
                        continue;
                    };
                    let namespaces = NamespaceRsUseSpeckExt::namespaces(&speck, db);
                    add_item(AnyRsElement::from(speck), namespaces, name_in_scope);
                }
            }
            for (name, items) in &expanded_items.named {
                for item in items {
                    if let Some(named) = item.cast::<AnyRsNamedElement>() {
                        let namespaces = namespaces_for_duplicates_check(db, &named);
                        add_item(AnyRsElement::from(named), namespaces, name.clone());
                    }
                }
            }
        } else {
            let mut children = Vec::new();
            named_children(&owner.syntax(db), recursively, &mut children);
            for item in children {
                let Some(name) = item.name(db) else {
                    continue;
                };
                let namespaces = namespaces_for_duplicates_check(db, &item);
                add_item(AnyRsElement::from(item), namespaces, name);
            }
        }

        let mut duplicates = DuplicatesMap::default();
        for (namespace, items_by_name) in items_all {
            for (name, items) in items_by_name {
                if items.len() == 1 {
                    continue;
                }
                for item in &items {
                    duplicates.insert(
                        item.clone(),
                        DuplicateInfo {
                            namespace,
                            name: name.clone(),
                            elements: items.clone(),
                        },
                    );
                }
            }
        }

        let duplicates = Arc::new(duplicates);
        file_map.lock().insert(owner_key, duplicates.clone());
        duplicates
    }
}

/// Whether `args` (an `RsTypeArgumentList` or `RsValueParameterList`) is a part of a type
/// rather than of an expression.
fn is_type_part(args: &SyntaxNode) -> bool {
    args.ancestors()
        .find(|it| {
            RsTypeReference::can_cast(it.kind())
                || it.kind() == SyntaxKind::TRAIT_REF.raw()
                || RsExpr::can_cast(it.kind())
        })
        .is_some_and(|it| !RsExpr::can_cast(it.kind()))
}

fn is_isize(ty: &Ty) -> bool {
    matches!(ty.kind(), TyKind::Integer(TyInteger::ISize, _))
}

fn is_illegal_lifetime_name(name: Option<&str>, edition: Option<Edition>) -> bool {
    let Some(name) = name else {
        return false;
    };
    if RsNamesValidator::RESERVED_LIFETIME_NAMES.contains(&name) {
        return false;
    }
    let mut chars = name.chars();
    chars.next();
    keywords(edition).contains(&chars.as_str())
}

fn is_invalid_label_name(name: &str, edition: Option<Edition>) -> bool {
    keywords(edition).contains(&name.strip_prefix('\'').unwrap_or(name))
}

fn keywords(edition: Option<Edition>) -> &'static [&'static str] {
    match edition {
        Some(edition) if edition <= Edition::Edition2015 => KEYWORDS_EDITION_2015,
        _ => KEYWORDS_EDITION_2018,
    }
}

const KEYWORDS_EDITION_2015: &[&str] = &[
    "abstract", "become", "box", "do", "final", "macro", "override", "priv", "typeof", "unsized",
    "virtual", "yield", "as", "break", "const", "continue", "crate", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while",
];

const KEYWORDS_EDITION_2018: &[&str] = &[
    "abstract", "become", "box", "do", "final", "macro", "override", "priv", "typeof", "unsized",
    "virtual", "yield", "as", "break", "const", "continue", "crate", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while", "async", "await", "dyn", "try",
];

#[cfg(test)]
mod tests {
    use rover_base::vfs::VfsPath;
    use rover_db::Change;

    use super::*;
    use crate::framework::annotator::AnnotationSession;

    /// The annotations of the nodes of `kind` in `text`, as the annotated text and the message.
    fn annotate(text: &str, kind: SyntaxKind) -> Vec<(String, Option<String>)> {
        let db = RoverDb::new();
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let root = db.rust_syntax(file_id).unwrap();
        let mut holder = AnnotationHolder::new(AnnotationSession::new(file_id));
        for node in root.descendants().filter(|it| it.kind() == kind.raw()) {
            RsErrorAnnotator.annotate_internal(&db, &SyntaxElement::Node(node), &mut holder);
        }
        holder
            .annotations()
            .iter()
            .map(|it| (text[it.range].to_owned(), it.message.clone()))
            .collect()
    }

    #[test]
    fn reports_break_outside_of_loop() {
        let annotations = annotate("fn main() { break; }", SyntaxKind::BREAK_EXPR);
        assert_eq!(annotations.len(), 1);
        assert_eq!(annotations[0].0, "break");
        assert!(annotations[0].1.as_deref().unwrap().ends_with("[E0268]"));

        assert!(annotate("fn main() { loop { break; } }", SyntaxKind::BREAK_EXPR).is_empty());
        let in_closure = annotate("fn main() { || { continue; }; }", SyntaxKind::CONT_EXPR);
        assert_eq!(in_closure.len(), 1);
        assert!(in_closure[0].1.as_deref().unwrap().ends_with("[E0267]"));
    }

    #[test]
    fn reports_inclusive_range_without_end() {
        let annotations = annotate("fn main() { let _ = 1..=; }", SyntaxKind::RANGE_EXPR);
        assert_eq!(annotations.len(), 1);
        assert_eq!(annotations[0].0, "..=");
        assert!(annotations[0].1.as_deref().unwrap().ends_with("[E0586]"));
    }

    #[test]
    fn reports_redundant_colon_colon_in_types() {
        let annotations = annotate("type T = Vec::<i32>;", SyntaxKind::TYPE_ARGUMENT_LIST);
        assert_eq!(annotations.len(), 1);
        assert_eq!(annotations[0].0, "::");
        assert!(
            annotate(
                "fn main() { Vec::<i32>::new(); }",
                SyntaxKind::TYPE_ARGUMENT_LIST
            )
            .is_empty()
        );
    }

    #[test]
    fn illegal_lifetime_names_depend_on_edition() {
        assert!(is_illegal_lifetime_name(
            Some("'fn"),
            Some(Edition::Edition2015)
        ));
        assert!(!is_illegal_lifetime_name(
            Some("'async"),
            Some(Edition::Edition2015)
        ));
        assert!(is_illegal_lifetime_name(
            Some("'async"),
            Some(Edition::Edition2018)
        ));
        assert!(is_illegal_lifetime_name(Some("'async"), None));
        assert!(!is_illegal_lifetime_name(Some("'static"), None));
        assert!(!is_illegal_lifetime_name(Some("'a"), None));
        assert!(!is_illegal_lifetime_name(None, None));
    }

    #[test]
    fn invalid_label_names() {
        assert!(is_invalid_label_name("'loop", None));
        assert!(is_invalid_label_name("'dyn", Some(Edition::Edition2021)));
        assert!(!is_invalid_label_name("'dyn", Some(Edition::Edition2015)));
        assert!(!is_invalid_label_name("'outer", None));
    }
}
