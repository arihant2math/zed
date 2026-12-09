//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsDanglingElseInspection.kt

use std::iter;

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects `else if` statements broken by new lines. A partial analogue of Clippy's
/// `suspicious_else_formatting` lint.
///
/// Quick fix 1: Remove `else`
/// Quick fix 2: Join `else if`
#[derive(Debug, Clone, Copy, Default)]
pub struct RsDanglingElseInspection;

impl RsLocalInspectionTool for RsDanglingElseInspection {
    fn short_name(&self) -> &'static str {
        "RsDanglingElse"
    }

    fn display_name(&self) -> String {
        RsBundle::message("dangling.else", &[])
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

/// The siblings following `element`.
fn right_siblings(element: &SyntaxElement) -> impl Iterator<Item = SyntaxElement> {
    iter::successors(
        element.next_sibling_or_token(),
        SyntaxElement::next_sibling_or_token,
    )
}
