//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsDiagnosticBasedInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{
    AnyRsElement, AnyRsInferenceContextOwner, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode,
    RsNode,
};
use rover_core::psi::ext::{RsExprRsUnaryExprExt, UnaryOperator};
use rover_core::types::ExtensionsRsInferenceContextOwnerExt;
use rover_core::types::extensions::{
    ExtensionsRsElementExt, ExtensionsRsExprExt, ExtensionsRsNamedElementExt,
};
use rover_core::types::infer::FoldExt;
use rover_core::types::ty::{Mutability, Ty, TyKind, TyReference};
use rover_core::utils::rs_diagnostic::{
    FixDescriptor, RsDiagnostic, RsDiagnosticInspectionClass, RsDiagnosticKind, Severity, TypeError,
};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsLetDecl, RsPat, RsUnaryExpr};
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::{SyntaxElement, SyntaxNode};

use crate::fixes::add_as_ty_fix::AddAsTyFix;
use crate::fixes::add_feature_attribute_fix::AddFeatureAttributeFix;
use crate::fixes::add_mutable_fix::AddMutableFix;
use crate::fixes::change_ref_to_mutable_fix::ChangeRefToMutableFix;
use crate::fixes::change_repr_attribute_fix::ChangeReprAttributeFix;
use crate::fixes::change_return_type_fix::ChangeReturnTypeFix;
use crate::fixes::convert_to_str_fix::{ConvertToImmutableStrFix, ConvertToMutStrFix};
use crate::fixes::convert_to_ty_using_from_trait_fix::ConvertToTyUsingFromTraitFix;
use crate::fixes::convert_to_ty_using_trait_fix::{
    ConvertToBorrowedTyFix, ConvertToBorrowedTyWithMutFix, ConvertToMutTyFix, ConvertToOwnedTyFix,
    ConvertToRefTyFix, ConvertToStringFix,
};
use crate::fixes::convert_to_ty_using_try_from_trait_fix::{
    ConvertToTyUsingFromStrAndUnpackFix, ConvertToTyUsingFromStrFix,
    ConvertToTyUsingTryFromTraitAndUnpackFix, ConvertToTyUsingTryFromTraitFix,
};
use crate::fixes::convert_to_ty_with_derefs_refs_fix::{
    ConvertToTyWithDerefsRefsFix, DerefRefPath,
};
use crate::fixes::convert_type_reference_fix::ConvertTypeReferenceFix;
use crate::fixes::make_public_fix::MakePublicFix;
use crate::fixes::remove_element_fix::RemoveElementFix;
use crate::fixes::remove_struct_literal_field_fix::RemoveStructLiteralFieldFix;
use crate::fixes::rs_convert_block_to_loop_fix::RsConvertBlockToLoopFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// An inspection reporting the diagnostics of type inference attributed to it.
pub trait RsDiagnosticBasedInspection: RsLocalInspectionTool {
    /// The class the reported diagnostics are attributed to, see
    /// [`RsDiagnostic::inspection_class`](rover_core::utils::rs_diagnostic::RsDiagnostic::inspection_class).
    fn inspection_class(&self) -> RsDiagnosticInspectionClass;
}

/// Reports type inference diagnostics that are not reliable enough to be enabled by default.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsExperimentalChecksInspection;

impl RsDiagnosticBasedInspection for RsExperimentalChecksInspection {
    fn inspection_class(&self) -> RsDiagnosticInspectionClass {
        RsDiagnosticInspectionClass::RsExperimentalChecksInspection
    }
}

impl RsLocalInspectionTool for RsExperimentalChecksInspection {
    fn short_name(&self) -> &'static str {
        "RsExperimentalChecks"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.experimental.checks.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn is_enabled_by_default(&self) -> bool {
        false
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor {
            holder,
            inspection_class: self.inspection_class(),
        }
        .visit(db, element);
    }
}

/// Reports type mismatches found by type inference.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsTypeCheckInspection;

impl RsDiagnosticBasedInspection for RsTypeCheckInspection {
    fn inspection_class(&self) -> RsDiagnosticInspectionClass {
        RsDiagnosticInspectionClass::RsTypeCheckInspection
    }
}

impl RsLocalInspectionTool for RsTypeCheckInspection {
    fn short_name(&self) -> &'static str {
        "RsTypeCheck"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.type.check.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor {
            holder,
            inspection_class: self.inspection_class(),
        }
        .visit(db, element);
    }
}

/// Visits the inference context owners (functions, constants, const parameters, array types,
/// paths, enum variant discriminants and default parameter values).
struct Visitor<'a, 'h> {
    holder: &'a mut RsProblemsHolder<'h>,
    inspection_class: RsDiagnosticInspectionClass,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        let Some(node) = element.as_node() else {
            return;
        };
        let Some(owner) =
            AnyRsInferenceContextOwner::from_psi_node(PsiNode::new(RsNode::from(node.clone())))
        else {
            return;
        };
        match owner {
            AnyRsInferenceContextOwner::Function(_)
            | AnyRsInferenceContextOwner::Constant(_)
            | AnyRsInferenceContextOwner::ConstParameter(_)
            | AnyRsInferenceContextOwner::ArrayType(_)
            | AnyRsInferenceContextOwner::Path(_)
            | AnyRsInferenceContextOwner::VariantDiscriminant(_)
            | AnyRsInferenceContextOwner::DefaultParameterValue(_) => {
                collect_diagnostics(db, self.holder, &owner, self.inspection_class);
            }
            _ => {}
        }
    }
}

/// Reports the diagnostics of the inference of `element` attributed to `inspection_class`.
fn collect_diagnostics(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    element: &AnyRsInferenceContextOwner,
    inspection_class: RsDiagnosticInspectionClass,
) {
    let tree = element.syntax(db).root();
    for diagnostic in &element.self_inference_result(db).diagnostics {
        if diagnostic.inspection_class() == inspection_class {
            add_to_holder(db, holder, &tree, diagnostic);
        }
    }
}

/// Reports `diagnostic`, found in the tree `tree`, as a problem of `holder`.
fn add_to_holder(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    tree: &SyntaxNode,
    diagnostic: &RsDiagnostic,
) {
    let Some(element) = resolve_key(tree, diagnostic.element) else {
        return;
    };
    let prepared = diagnostic.prepare(db);
    let highlight_type = match prepared.severity {
        Severity::Info => ProblemHighlightType::Information,
        Severity::Warn => ProblemHighlightType::Warning,
        Severity::Error => ProblemHighlightType::GenericError,
        Severity::UnknownSymbol => ProblemHighlightType::LikeUnknownSymbol,
    };
    let mut fixes: Vec<Box<dyn LocalQuickFix>> = prepared
        .fixes
        .iter()
        .filter_map(|fix| quick_fix(db, tree, &fix.fix))
        .collect();
    if let (RsDiagnosticKind::TypeError(error), Some(node)) =
        (&diagnostic.kind, psi_node(element.clone()))
    {
        fixes.extend(type_error_fixes(db, error, &node));
    }
    let description = prepared.full_description();
    let end_element = diagnostic
        .end_element
        .and_then(|end_element| resolve_key(tree, end_element))
        .and_then(psi_node);
    match (psi_node(element.clone()), end_element) {
        (Some(start), Some(end)) => holder.register_problem_with_end_element(
            db,
            &start,
            &end,
            description,
            highlight_type,
            fixes,
        ),
        (Some(start), None) => {
            holder.register_problem_with_highlight_type(
                db,
                &start,
                description,
                highlight_type,
                fixes,
            );
        }
        (None, _) => {
            let Some(parent) = element.parent().and_then(|parent| psi_node(parent.into())) else {
                return;
            };
            let Some(range) = element
                .text_range()
                .checked_sub(parent.text_range().start())
            else {
                return;
            };
            holder.register_problem_with_highlight_type_and_range(
                db,
                &parent,
                description,
                highlight_type,
                range,
                fixes,
            );
        }
    }
}

fn boxed(fix: impl LocalQuickFix + 'static) -> Box<dyn LocalQuickFix> {
    Box::new(fix)
}

/// The fixes of a mismatched types error reported for `element`.
fn type_error_fixes(
    db: &RoverDb,
    error: &TypeError,
    element: &PsiNode<RsNode>,
) -> Vec<Box<dyn LocalQuickFix>> {
    let mut fixes = Vec::new();
    if let Some(rs_element) = AnyRsElement::from_psi_node(element.clone()) {
        if let Some(expr) = element.cast::<RsExpr>() {
            fixes.extend(expr_type_error_fixes(db, error, &expr));
        }
        if let Some(fix) =
            ChangeReturnTypeFix::create_if_compatible(db, &rs_element, &error.actual_ty)
        {
            fixes.push(boxed(fix));
        }
        if let Some(fix) =
            ChangeReprAttributeFix::create_if_compatible(db, &rs_element, &error.actual_ty)
        {
            fixes.push(boxed(fix));
        }
    }

    if let Some(let_decl) = element.parent(db).and_then(|it| it.cast::<RsLetDecl>())
        && let Some(type_reference) = let_decl.type_reference(db)
        && let Some(RsPat::PatIdent(pat)) = let_decl.syntax_node(db).pat()
        && !error
            .actual_ty
            .contains_ty_of_class(|it| matches!(it.kind(), TyKind::Unknown | TyKind::Anon(_)))
    {
        let identifier = pat
            .pat_binding()
            .and_then(|it| it.identifier())
            .map_or_else(|| "?".to_owned(), |it| it.text().to_owned());
        fixes.push(boxed(ConvertTypeReferenceFix::new(
            db,
            type_reference,
            identifier,
            error.actual_ty.clone(),
        )));
    }
    fixes
}

/// The fixes converting `element` to the expected type of a mismatched types error.
fn expr_type_error_fixes(
    db: &RoverDb,
    error: &TypeError,
    element: &PsiNode<RsExpr>,
) -> Vec<Box<dyn LocalQuickFix>> {
    let expected_ty = &error.expected_ty;
    let actual_ty = &error.actual_ty;
    let mut fixes = Vec::new();
    if expected_ty.is_numeric() && error.is_actual_ty_numeric() {
        fixes.push(boxed(AddAsTyFix::new(
            db,
            element.clone(),
            expected_ty.clone(),
        )));
        return fixes;
    }

    let (lookup, items) = element.impl_lookup_and_known_items(db);
    if error.is_from_actual_impl_for_expected(&items, &lookup) {
        fixes.push(boxed(ConvertToTyUsingFromTraitFix::new(
            db,
            element.clone(),
            expected_ty.clone(),
        )));
    } else if let Some(err_ty) =
        error.err_ty_of_try_from_actual_impl_for_ty(expected_ty, &items, &lookup)
    {
        fixes.push(boxed(ConvertToTyUsingTryFromTraitAndUnpackFix::new(
            db,
            element.clone(),
            expected_ty.clone(),
            err_ty,
        )));
    }
    if let Some(err_ty) =
        error.if_actual_is_str_get_err_ty_of_from_str_impl_for_ty(expected_ty, &items, &lookup)
    {
        fixes.push(boxed(ConvertToTyUsingFromStrAndUnpackFix::new(
            db,
            element.clone(),
            expected_ty.clone(),
            err_ty,
        )));
    }
    if error.is_to_owned_impl_with_expected_for_actual(&items, &lookup) {
        fixes.push(boxed(ConvertToOwnedTyFix::new(
            db,
            element.clone(),
            expected_ty,
        )));
    }

    let string_ty = items.string(db).as_ty(db);
    if expected_ty.is_equivalent_to(Some(&string_ty))
        && (error.is_to_string_impl_for_actual(&items, &lookup) || error.is_actual_ty_numeric())
    {
        fixes.push(boxed(ConvertToStringFix::new(element.clone())));
    } else if let TyKind::Reference(expected_ref) = expected_ty.kind() {
        match expected_ref.mutability {
            Mutability::Immutable => {
                let borrow = items.borrow(db);
                if error.is_trait_with_ty_subst_impl_for_actual(
                    &lookup,
                    borrow.as_ref(),
                    expected_ref,
                ) {
                    fixes.push(boxed(ConvertToBorrowedTyFix::new(
                        db,
                        element.clone(),
                        expected_ty,
                    )));
                }
                let as_ref = items.as_ref(db);
                if error.is_trait_with_ty_subst_impl_for_actual(
                    &lookup,
                    as_ref.as_ref(),
                    expected_ref,
                ) {
                    fixes.push(boxed(ConvertToRefTyFix::new(
                        db,
                        element.clone(),
                        expected_ty,
                    )));
                }
            }
            Mutability::Mutable => {
                if let TyKind::Reference(actual_ref) = actual_ty.kind()
                    && actual_ref.mutability == Mutability::Immutable
                    && let Some(unary) = element.cast::<RsUnaryExpr>()
                    && unary.operator_type(db) == UnaryOperator::Ref
                {
                    fixes.push(boxed(ChangeRefToMutableFix::new(unary)));
                }

                if element.is_mutable(db)
                    && lookup
                        .coercion_sequence(actual_ty.clone())
                        .all(|it| match it.kind() {
                            TyKind::Reference(it) => it.mutability == Mutability::Mutable,
                            _ => true,
                        })
                {
                    let borrow_mut = items.borrow_mut(db);
                    if error.is_trait_with_ty_subst_impl_for_actual(
                        &lookup,
                        borrow_mut.as_ref(),
                        expected_ref,
                    ) {
                        fixes.push(boxed(ConvertToBorrowedTyWithMutFix::new(
                            db,
                            element.clone(),
                            expected_ty,
                        )));
                    }
                    let as_mut = items.as_mut(db);
                    if error.is_trait_with_ty_subst_impl_for_actual(
                        &lookup,
                        as_mut.as_ref(),
                        expected_ref,
                    ) {
                        fixes.push(boxed(ConvertToMutTyFix::new(
                            db,
                            element.clone(),
                            expected_ty,
                        )));
                    }
                }
            }
        }
    } else if let TyKind::Adt(expected_adt) = expected_ty.kind()
        && items.result(db).as_ref() == Some(&expected_adt.item)
        && let [exp_ok_ty, exp_err_ty, ..] = expected_adt.type_arguments.as_slice()
    {
        let try_from_err_ty =
            error.err_ty_of_try_from_actual_impl_for_ty(exp_ok_ty, &items, &lookup);
        if exp_err_ty.is_equivalent_to(try_from_err_ty.as_ref()) {
            fixes.push(boxed(ConvertToTyUsingTryFromTraitFix::new(
                db,
                element.clone(),
                exp_ok_ty.clone(),
            )));
        }
        let from_str_err_ty =
            error.if_actual_is_str_get_err_ty_of_from_str_impl_for_ty(exp_ok_ty, &items, &lookup);
        if exp_err_ty.is_equivalent_to(from_str_err_ty.as_ref()) {
            fixes.push(boxed(ConvertToTyUsingFromStrFix::new(
                db,
                element.clone(),
                exp_ok_ty.clone(),
            )));
        }
    }
    if actual_ty.is_equivalent_to(Some(&string_ty)) {
        let ref_str_ty = |mutability| Ty::from(TyReference::new(Ty::str(), mutability));
        if expected_ty.is_equivalent_to(Some(&ref_str_ty(Mutability::Immutable))) {
            fixes.push(boxed(ConvertToImmutableStrFix::new(element.clone())));
        } else if expected_ty.is_equivalent_to(Some(&ref_str_ty(Mutability::Mutable))) {
            fixes.push(boxed(ConvertToMutStrFix::new(element.clone())));
        }
    }

    if let Some((derefs, refs)) = error.deref_ref_path_from_actual_to_expected(db, &lookup, element)
    {
        fixes.push(boxed(ConvertToTyWithDerefsRefsFix::new(
            db,
            element.clone(),
            expected_ty,
            DerefRefPath::new(derefs, refs),
        )));
    }
    fixes
}

fn psi_node(element: SyntaxElement) -> Option<PsiNode<RsNode>> {
    element
        .into_node()
        .map(|node| PsiNode::new(RsNode::from(node)))
}

/// The node or token `key` identifies in `tree`.
fn resolve_key(tree: &SyntaxNode, key: NodeKey) -> Option<SyntaxElement> {
    let root = tree.root();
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

/// The quick fix `fix` describes.
fn quick_fix(
    db: &RoverDb,
    tree: &SyntaxNode,
    fix: &FixDescriptor,
) -> Option<Box<dyn LocalQuickFix>> {
    Some(match fix {
        FixDescriptor::AddFeatureAttribute {
            feature_name,
            element,
        } => Box::new(AddFeatureAttributeFix::new(
            feature_name.to_string(),
            resolve_key(tree, *element)?,
        )),
        FixDescriptor::RemoveStructLiteralField {
            field,
            removing_field_name,
        } => Box::new(RemoveStructLiteralFieldFix::new(
            field.clone(),
            removing_field_name.clone(),
        )),
        FixDescriptor::RemoveElement {
            element,
            removing_element_name,
        } => Box::new(RemoveElementFix::new(
            resolve_key(tree, *element)?,
            removing_element_name.clone(),
        )),
        FixDescriptor::MakePublic {
            element,
            element_name,
            within_one_crate,
        } => Box::new(MakePublicFix::create_if_compatible(
            db,
            element,
            element_name.as_deref(),
            *within_one_crate,
        )?),
        FixDescriptor::AddMutable { binding } => Box::new(AddMutableFix::new(
            db,
            AnyRsNamedElement::from_psi_node(binding.clone())?,
        )),
        FixDescriptor::ConvertBlockToLoop { element } => {
            Box::new(RsConvertBlockToLoopFix::new(element.clone()))
        }
        FixDescriptor::Ide(_) => return None,
    })
}
