//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsFieldInitShorthandInspection.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Suggests the field init shorthand for struct literal fields like `S { foo: foo }`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsFieldInitShorthandInspection;

impl RsLocalInspectionTool for RsFieldInitShorthandInspection {
    fn short_name(&self) -> &'static str {
        "RsFieldInitShorthand"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.field.init.shorthand.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn is_syntax_only(&self) -> bool {
        true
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
