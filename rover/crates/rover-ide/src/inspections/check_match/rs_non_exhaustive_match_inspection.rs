//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/checkMatch/RsNonExhaustiveMatchInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMatchExpr;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;

pub struct RsNonExhaustiveMatchInspection;

impl RsNonExhaustiveMatchInspection {
    fn visit_match_expr(
        &self,
        db: &RoverDb,
        match_expr: &PsiNode<RsMatchExpr>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsNonExhaustiveMatchInspection {
    fn short_name(&self) -> &'static str {
        "RsNonExhaustiveMatch"
    }

    fn display_name(&self) -> String {
        RsBundle::message("non.exhaustive.match", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        todo!()
    }
}
