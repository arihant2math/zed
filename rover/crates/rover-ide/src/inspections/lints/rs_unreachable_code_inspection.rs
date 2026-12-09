//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsUnreachableCodeInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::RsProblemsHolder;
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Reports code that is never executed according to the control flow graph of a function
/// (`unreachable_code`).
#[derive(Debug, Default, Clone, Copy)]
pub struct RsUnreachableCodeInspection;

impl RsUnreachableCodeInspection {
    fn visit_function(
        &self,
        db: &RoverDb,
        func: &PsiNode<RsFunction>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }

    fn register_unreachable_problem(
        &self,
        db: &RoverDb,
        holder: &mut RsProblemsHolder<'_>,
        func: &PsiNode<RsFunction>,
        range: TextRange,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsUnreachableCodeInspection {
    fn short_name(&self) -> &'static str {
        "RsUnreachableCode"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.message.unreachable.code", &[])
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(func) = node_of::<RsFunction>(element) {
            self.visit_function(db, &func, holder);
        }
    }
}

impl RsLintInspection for RsUnreachableCodeInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::UnreachableCode)
    }
}

/// Merges intersecting (including adjacent) text ranges, sorted by start and then by end
/// offset, into one.
fn merge_ranges(sorted_ranges: &[TextRange]) -> Vec<TextRange> {
    todo!()
}
