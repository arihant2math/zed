//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/SplitIfIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::LogicOp;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBinaryExpr, RsBinaryOp, RsCondition, RsExpr, RsIfExpr};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Splits an `if` at a `&&` or `||` of its condition into nested or successive `if`s.
#[derive(Debug, Clone, Copy, Default)]
pub struct SplitIfIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SplitIfIntentionContext {
    pub binary_op: PsiNode<RsBinaryOp>,
    pub operator_type: LogicOp,
    pub condition_expr: PsiNode<RsExpr>,
    pub if_expr: PsiNode<RsIfExpr>,
}

impl RsElementBaseIntentionAction for SplitIfIntention {
    type Ctx = SplitIfIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.split.into.if.s", &[])
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.split.if", &[])
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<SplitIfIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: SplitIfIntentionContext) {
        todo!()
    }
}

/// The text of `condition` before the operator `op`.
fn left_part(db: &RoverDb, condition: &PsiNode<RsExpr>, op: &PsiNode<RsBinaryOp>) -> String {
    todo!()
}

/// The text of `condition` after the operator `op`.
fn right_part(db: &RoverDb, condition: &PsiNode<RsExpr>, op: &PsiNode<RsBinaryOp>) -> String {
    todo!()
}

/// The condition `expr` is a part of, through parentheses and binary expressions with the same
/// operator.
fn find_condition(db: &RoverDb, expr: &PsiNode<RsBinaryExpr>) -> Option<PsiNode<RsCondition>> {
    todo!()
}

fn create_or_or(
    left_condition: &str,
    right_condition: &str,
    then_branch: &str,
    else_branch: &str,
) -> String {
    format!(
        "if {left_condition} {then_branch} else if {right_condition} {then_branch} {else_branch}"
    )
}

fn create_and_and(
    left_condition: &str,
    right_condition: &str,
    then_branch: &str,
    else_branch: &str,
) -> String {
    format!(
        "if {left_condition} {{ if {right_condition} {then_branch} {else_branch} }} {else_branch}"
    )
}
