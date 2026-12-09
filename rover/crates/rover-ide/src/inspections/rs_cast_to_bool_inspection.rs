//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsCastToBoolInspection.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects casts of primitive non-`bool` values to `bool` (E0054).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsCastToBoolInspection;

impl RsLocalInspectionTool for RsCastToBoolInspection {
    fn short_name(&self) -> &'static str {
        "RsCastToBool"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.cast.to.bool.display.name", &[])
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
