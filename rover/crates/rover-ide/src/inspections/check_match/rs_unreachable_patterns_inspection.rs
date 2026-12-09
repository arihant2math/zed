//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/checkMatch/RsUnreachablePatternsInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMatchExpr;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::RsProblemsHolder;
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::{RsLint, RsLintInspection};

pub struct RsUnreachablePatternsInspection;

impl RsUnreachablePatternsInspection {
    fn visit_match_expr(
        &self,
        db: &RoverDb,
        match_expr: &PsiNode<RsMatchExpr>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }

    fn check_unreachable_patterns(
        &self,
        db: &RoverDb,
        match_: &PsiNode<RsMatchExpr>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsUnreachablePatternsInspection {
    fn short_name(&self) -> &'static str {
        "RsUnreachablePatterns"
    }

    fn display_name(&self) -> String {
        RsBundle::message("unreachable.patterns", &[])
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        todo!()
    }
}

impl RsLintInspection for RsUnreachablePatternsInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::UnreachablePattern)
    }
}
