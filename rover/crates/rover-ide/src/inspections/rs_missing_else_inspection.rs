//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsMissingElseInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsIfExpr;
use rover_syntax::red::SyntaxElement;

use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Checks for potentially missing `else`s. A partial analogue of Clippy's
/// `suspicious_else_formatting`.
///
/// Quick fix: Change to `else if`
#[derive(Debug, Clone, Copy, Default)]
pub struct RsMissingElseInspection;

impl RsLocalInspectionTool for RsMissingElseInspection {
    fn short_name(&self) -> &'static str {
        "RsMissingElse"
    }

    fn display_name(&self) -> String {
        RsBundle::message("missing.else", &[])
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

/// The `if` expression `element` is, or starts with if it is an expression statement.
fn extract_if(element: Option<&SyntaxElement>) -> Option<PsiNode<RsIfExpr>> {
    todo!()
}
