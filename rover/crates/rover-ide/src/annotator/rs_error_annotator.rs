//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsErrorAnnotator.kt

use std::sync::Arc;

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::TextRange;
use rover_core::lang_core::compiler_feature::CompilerFeature;
use rover_core::psi::element::{
    AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode,
};
use rover_core::psi::ext::*;
use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::known_items::KnownItemsRsElementExt;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::{RsCallable, TyKind};
use rover_core::utils::rs_diagnostic::{
    FixDescriptor, FunctionType, IdeFix, QuickFixWithRange, RsDiagnostic, RsDiagnosticKind,
    SUPPORTED_CALLING_CONVENTIONS,
};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsCallExpr, RsExpr, RsFunction, RsMethodCall, RsValueArgumentList,
};
use rover_syntax::ptr::{NodeKey, SyntaxNodePtr};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use smol_str::SmolStr;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::fixes::add_feature_attribute_fix::AddFeatureAttributeFix;
use crate::fixes::add_module_file_fix::AddModuleFileFix;
use crate::fixes::add_mutable_fix::AddMutableFix;
use crate::fixes::add_pat_rest_fix::AddPatRestFix;
use crate::fixes::add_self_fix::{AddSelfFix, SelfType};
use crate::fixes::add_struct_fields_pat_fix::AddStructFieldsPatFix;
use crate::fixes::add_unsafe_fix::AddUnsafeFix;
use crate::fixes::convert_to_sized_type_fix::{ConvertToBoxFix, ConvertToReferenceFix};
use crate::fixes::create_lifetime_parameter_from_usage_fix::CreateLifetimeParameterFromUsageFix;
use crate::fixes::enclose_expr_in_braces_fix::EncloseExprInBracesFix;
use crate::fixes::fix_vis_restriction::FixVisRestriction;
use crate::fixes::make_public_fix::MakePublicFix;
use crate::fixes::name_suggestion_fix::NameSuggestionFix;
use crate::fixes::remove_attr_fix::RemoveAttrFix;
use crate::fixes::remove_element_fix::RemoveElementFix;
use crate::fixes::remove_struct_literal_field_fix::RemoveStructLiteralFieldFix;
use crate::fixes::replace_with_std_mem_drop_fix::ReplaceWithStdMemDropFix;
use crate::fixes::rs_convert_block_to_loop_fix::RsConvertBlockToLoopFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{
    AnnotationBuilder, AnnotationHolder, HighlightSeverity, ProblemHighlightType,
    RsAnnotationHolder, SharedFix, diagnostic_highlight,
};

mod attributes;
mod duplicates;
mod expressions;
mod functions;
mod impls;
mod imports;
mod items;
mod labels_and_lifetimes;
mod paths;
mod patterns;
mod precise_capturing;
mod types;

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
            .value_parameter_list(db)
            .map(|_| function.value_parameters(db).len())?;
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

fn has_kind(node: &PsiNode<RsNode>, kind: SyntaxKind) -> bool {
    node.kind() == kind
}

fn is_kind(element: Option<&PsiNode<RsNode>>, kind: SyntaxKind) -> bool {
    element.is_some_and(|it| it.kind() == kind)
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

/// The name of a field declaration: its identifier, or its position for tuple fields.
fn field_name(db: &RoverDb, field: &AnyRsFieldDecl) -> Option<SmolStr> {
    match field {
        AnyRsFieldDecl::NamedFieldDecl(field) => field.name(db),
        AnyRsFieldDecl::TupleFieldDecl(field) => RsTupleFieldDeclExt::name(field, db),
    }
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
        let (severity, highlight_type) = diagnostic_highlight(prepared.severity);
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
}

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
}
