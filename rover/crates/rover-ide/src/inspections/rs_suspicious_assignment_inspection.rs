//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsSuspiciousAssignmentInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsUnaryExpr};
use rover_syntax::red::SyntaxElement;

use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Checks for use of the non-existent `=*`, `=!` and `=-` operators that are probably typos
/// but can be compiled. Analogue of Clippy's `suspicious_assignment_formatting`.
///
/// Quick fix 1: Change `a =? b` to `a ?= b`
/// Quick fix 2: Change `a =? b` to `a = ?b`
#[derive(Debug, Clone, Copy, Default)]
pub struct RsSuspiciousAssignmentInspection;

/// Texts longer than this are abbreviated to [`LONG_TEXT_SUBST`] in the problem description.
const LONG_TEXT_THRESHOLD: usize = 10;
const LONG_TEXT_SUBST: &str = "..";

impl RsLocalInspectionTool for RsSuspiciousAssignmentInspection {
    fn short_name(&self) -> &'static str {
        "RsSuspiciousAssignment"
    }

    fn display_name(&self) -> String {
        RsBundle::message("suspicious.assignment", &[])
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

/// The distance between the start points of `element` and `other`.
fn distance_to(element: &SyntaxElement, other: &SyntaxElement) -> i64 {
    i64::from(u32::from(other.text_range().start()))
        - i64::from(u32::from(element.text_range().start()))
}

fn compact(text: &str) -> &str {
    if text.chars().count() <= LONG_TEXT_THRESHOLD {
        text
    } else {
        LONG_TEXT_SUBST
    }
}

/// The first unary expression on the left side of `el`.
fn find_unary_expr(db: &RoverDb, el: Option<&PsiNode<RsExpr>>) -> Option<PsiNode<RsUnaryExpr>> {
    todo!()
}
