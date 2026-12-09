//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsAsyncMainFunctionInspection.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects `async fn main` without an attribute macro running an async runtime (E0752).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsAsyncMainFunctionInspection;

impl RsLocalInspectionTool for RsAsyncMainFunctionInspection {
    fn short_name(&self) -> &'static str {
        "RsAsyncMainFunction"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.async.main.function.display.name", &[])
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
