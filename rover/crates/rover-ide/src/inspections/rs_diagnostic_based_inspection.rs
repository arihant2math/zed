//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsDiagnosticBasedInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{
    AnyRsInferenceContextOwner, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use rover_core::types::ExtensionsRsInferenceContextOwnerExt;
use rover_core::utils::rs_diagnostic::{
    FixDescriptor, RsDiagnostic, RsDiagnosticInspectionClass, Severity,
};
use rover_db::RoverDb;
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::{SyntaxElement, SyntaxNode};

use crate::fixes::add_feature_attribute_fix::AddFeatureAttributeFix;
use crate::fixes::add_mutable_fix::AddMutableFix;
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
    let fixes: Vec<Box<dyn LocalQuickFix>> = prepared
        .fixes
        .iter()
        .filter_map(|fix| quick_fix(db, tree, &fix.fix))
        .collect();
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
