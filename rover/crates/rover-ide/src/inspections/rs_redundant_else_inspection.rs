//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsRedundantElseInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsCondition, RsElseBranch, RsLetElseBranch};
use rover_syntax::red::SyntaxElement;

use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects redundant `else` statements preceded by an irrefutable pattern.
///
/// Quick fix: Remove `else`
///
/// See also [`RsConstantConditionIfInspection`](crate::inspections::RsConstantConditionIfInspection).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsRedundantElseInspection;

impl RsLocalInspectionTool for RsRedundantElseInspection {
    fn short_name(&self) -> &'static str {
        "RsRedundantElse"
    }

    fn display_name(&self) -> String {
        RsBundle::message("redundant.else", &[])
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

impl Visitor<'_, '_> {
    /// Reports the `else` at `text_range` of `expr`, offering to remove `expr`.
    fn register_problem(&mut self, db: &RoverDb, expr: &AnyRsElement, text_range: TextRange) {
        todo!()
    }
}

/// Whether a condition of the `if` expression the branch belongs to, or of an enclosing `if`
/// of the same `else if` cascade, is an irrefutable `let`.
fn is_redundant_rs_else_branch(db: &RoverDb, else_branch: &PsiNode<RsElseBranch>) -> bool {
    todo!()
}

/// Whether the pattern of the `let` declaration is irrefutable.
fn is_redundant_rs_let_else_branch(db: &RoverDb, else_branch: &PsiNode<RsLetElseBranch>) -> bool {
    todo!()
}

/// Whether the condition is a `let` with only irrefutable patterns.
fn is_redundant_rs_condition(db: &RoverDb, condition: &PsiNode<RsCondition>) -> bool {
    todo!()
}
