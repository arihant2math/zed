//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsPathStatementsInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExprStmt;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Analogue of rustc's `path_statements`: reports statements consisting of a path only, which
/// either have no effect or drop the value.
#[derive(Debug, Default, Clone, Copy)]
pub struct RsPathStatementsInspection;

impl RsPathStatementsInspection {
    fn visit_expr_stmt(
        &self,
        db: &RoverDb,
        expr_stmt: &PsiNode<RsExprStmt>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsPathStatementsInspection {
    fn short_name(&self) -> &'static str {
        "RsPathStatements"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.path.statements.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(expr_stmt) = node_of::<RsExprStmt>(element) {
            self.visit_expr_stmt(db, &expr_stmt, holder);
        }
    }
}

impl RsLintInspection for RsPathStatementsInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::PathStatements)
    }
}
