//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsTryMacroInspection.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Suggests changing the `try!` macro to the `?` operator.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsTryMacroInspection;

impl RsLocalInspectionTool for RsTryMacroInspection {
    fn short_name(&self) -> &'static str {
        "RsTryMacro"
    }

    fn display_name(&self) -> String {
        RsBundle::message("try.macro.usage", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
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
