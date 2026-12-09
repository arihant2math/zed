//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsAssignToImmutableInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBinaryExpr, RsExpr, RsUnaryExpr};
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects assignments to fields, indexed contents and dereferences of immutable bindings
/// (E0594).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsAssignToImmutableInspection;

impl RsLocalInspectionTool for RsAssignToImmutableInspection {
    fn short_name(&self) -> &'static str {
        "RsAssignToImmutable"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.assign.to.immutable.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor { holder }.visit(db, element);
    }
}

struct Visitor<'a, 'h> {
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        todo!()
    }
}

fn check_assignment(db: &RoverDb, expr: &PsiNode<RsBinaryExpr>, holder: &mut RsProblemsHolder<'_>) {
    todo!()
}

fn register_dereference_problem(
    db: &RoverDb,
    left: &PsiNode<RsUnaryExpr>,
    holder: &mut RsProblemsHolder<'_>,
    expr: &PsiNode<RsBinaryExpr>,
) {
    todo!()
}

/// Reports the assignment `expr`, offering to make the binding of `assignee_expr` mutable.
fn register_problem(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    message: &str,
    expr: &PsiNode<RsExpr>,
    assignee_expr: Option<&PsiNode<RsExpr>>,
) {
    todo!()
}
