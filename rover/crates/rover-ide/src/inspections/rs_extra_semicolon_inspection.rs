//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsExtraSemicolonInspection.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Suggests to remove a semicolon in situations like
///
/// ```text
/// fn foo() -> i32 { 92; }
/// ```
#[derive(Debug, Clone, Copy, Default)]
pub struct RsExtraSemicolonInspection;

impl RsLocalInspectionTool for RsExtraSemicolonInspection {
    fn short_name(&self) -> &'static str {
        "RsExtraSemicolon"
    }

    fn display_name(&self) -> String {
        RsBundle::message("extra.semicolon", &[])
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
