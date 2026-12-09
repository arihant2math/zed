//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsReassignImmutableInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExpr;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects reassignments of immutable bindings (E0384).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsReassignImmutableInspection;

impl RsLocalInspectionTool for RsReassignImmutableInspection {
    fn short_name(&self) -> &'static str {
        "RsReassignImmutable"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.reassign.immutable.display.name", &[])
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

/// Reports the reassignment `expr`, offering to make the binding of `name_expr` mutable.
fn register_problem(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    expr: &PsiNode<RsExpr>,
    name_expr: &PsiNode<RsExpr>,
) {
    todo!()
}
