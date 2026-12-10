//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/SplitIfIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::{
    BinaryOperator, BoolOp, LogicOp, RsExprRsBinaryExprExt, RsExprRsBinaryOpExt,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsBinaryExpr, RsBinaryOp, RsCondition, RsExpr, RsIfExpr};
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::add_remaining_arms_fix::{commit_syntax_edit, reformat_ranges};
use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiModificationUtil;
use crate::utils::expr_utils::{ExprUtilsRsConditionExt, ExprUtilsRsExprExt};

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
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<SplitIfIntentionContext> {
        let bin_expr = PsiNode::new(element.parent_ancestors().find_map(RsBinaryExpr::cast)?);
        if !matches!(
            bin_expr.operator_type(db),
            BinaryOperator::Bool(BoolOp::Logic(_))
        ) {
            return None;
        }
        let binary_op = bin_expr.binary_op(db)?;
        let BinaryOperator::Bool(BoolOp::Logic(operator_type)) = binary_op.operator_type(db) else {
            return None;
        };
        if element.parent()? != binary_op.syntax(db) {
            return None;
        }
        let condition = find_condition(db, &bin_expr)?;
        let has_let = condition.syntax_node(db).expr().is_some_and(|expr| {
            expr.syntax()
                .descendants()
                .any(|node| node.kind() == SyntaxKind::LET_EXPR.raw())
        });
        if has_let {
            return None;
        }
        let condition_expr = condition.skip_paren_expr_down(db)?;
        let if_expr = condition.ancestor_or_self::<PsiNode<RsIfExpr>>(db)?;
        if !PsiModificationUtil::can_replace(db, &if_expr.syntax(db).into()) {
            return None;
        }
        Some(SplitIfIntentionContext {
            binary_op,
            operator_type,
            condition_expr,
            if_expr,
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: SplitIfIntentionContext) {
        let db = ctx.db;
        let SplitIfIntentionContext {
            binary_op,
            operator_type,
            condition_expr,
            if_expr,
        } = applicable;
        let if_syntax = if_expr.syntax_node(db);
        let then_branch = if_syntax
            .block()
            .map_or_else(|| "{ }".to_owned(), |block| block.syntax().text());
        let else_branch = if_syntax
            .else_branch()
            .map_or_else(String::new, |branch| branch.syntax().text());

        let left_condition = left_part(db, &condition_expr, &binary_op);
        let right_condition = right_part(db, &condition_expr, &binary_op);
        let generated_code = match operator_type {
            LogicOp::And => create_and_and(
                &left_condition,
                &right_condition,
                &then_branch,
                &else_branch,
            ),
            LogicOp::Or => create_or_or(
                &left_condition,
                &right_condition,
                &then_branch,
                &else_branch,
            ),
        };

        let Some(RsExpr::IfExpr(new_if_expr)) =
            RsPsiFactory::new().try_create_expression(&generated_code)
        else {
            tracing::error!("cannot split `if`: `{generated_code}` is not an `if` expression");
            return;
        };
        let old = if_expr.syntax(db);
        let new_range = TextRange::at(
            old.text_range().start(),
            new_if_expr.syntax().text_range().len(),
        );
        let mut editor = SyntaxEditor::new(old.root());
        editor.replace(old, new_if_expr.syntax().clone());
        let result = commit_syntax_edit(ctx, editor)
            .and_then(|committed| reformat_ranges(ctx, committed.file_id, &[new_range]));
        if let Err(error) = result {
            tracing::error!("cannot split `if`: {error}");
        }
    }
}

/// The text of `condition` before the operator `op`.
fn left_part(db: &RoverDb, condition: &PsiNode<RsExpr>, op: &PsiNode<RsBinaryOp>) -> String {
    let end = op.text_range().start() - condition.text_range().start();
    condition.text(db)[..usize::from(end)].to_owned()
}

/// The text of `condition` after the operator `op`.
fn right_part(db: &RoverDb, condition: &PsiNode<RsExpr>, op: &PsiNode<RsBinaryOp>) -> String {
    let start = op.text_range().end() - condition.text_range().start();
    condition.text(db)[usize::from(start)..].to_owned()
}

/// The condition `expr` is a part of, through parentheses and binary expressions with the same
/// operator.
fn find_condition(db: &RoverDb, expr: &PsiNode<RsBinaryExpr>) -> Option<PsiNode<RsCondition>> {
    let operator_type = expr.operator_type(db);
    let mut parent = PsiNode::<RsExpr>::new(RsExpr::BinaryExpr(expr.syntax_node(db)))
        .skip_paren_expr_up(db)
        .parent(db);
    while let Some(binary_expr) = parent
        .as_ref()
        .and_then(|parent| parent.cast::<RsBinaryExpr>())
        .filter(|binary_expr| binary_expr.operator_type(db) == operator_type)
    {
        parent = binary_expr.parent(db);
    }
    parent?.cast::<RsCondition>()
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
