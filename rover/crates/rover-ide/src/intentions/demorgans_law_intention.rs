//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/DemorgansLawIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{BinaryOperator, BoolOp, LogicOp, RsBinaryOpExt, RsExprRsBinaryExprExt};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::utils::{RsBooleanExpUtilsPsiElementExt, RsBooleanExpUtilsRsBinaryExprExt};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsBinaryExpr, RsExpr, RsParenExpr, RsUnaryExpr};
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Applies De Morgan's law to a chain of `&&` or `||`: `a && b` becomes `!(!a || !b)`.
#[derive(Debug, Clone, Copy, Default)]
pub struct DemorgansLawIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DemorgansLawIntentionContext {
    pub binary_expr: PsiNode<RsBinaryExpr>,
    pub binary_op_type: BinaryOperator,
}

impl RsElementBaseIntentionAction for DemorgansLawIntention {
    type Ctx = DemorgansLawIntentionContext;

    fn text(&self) -> String {
        String::new()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.demorgan.s.law", &[])
    }

    fn text_for(&self, ctx: &DemorgansLawIntentionContext) -> String {
        match ctx.binary_op_type {
            BinaryOperator::Bool(BoolOp::Logic(LogicOp::And)) => {
                RsBundle::message("intention.name.demorgan.s.law.replace.with2", &[])
            }
            BinaryOperator::Bool(BoolOp::Logic(LogicOp::Or)) => {
                RsBundle::message("intention.name.demorgan.s.law.replace.with", &[])
            }
            _ => String::new(),
        }
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<DemorgansLawIntentionContext> {
        let binary_expr = PsiNode::new(
            element
                .parent_ancestors()
                .find_map(<RsBinaryExpr as AstNode>::cast)?,
        );
        let binary_op_type = binary_expr.operator_type(db);
        if matches!(binary_op_type, BinaryOperator::Bool(BoolOp::Logic(_))) {
            return Some(DemorgansLawIntentionContext {
                binary_expr,
                binary_op_type,
            });
        }
        None
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: DemorgansLawIntentionContext) {
        let DemorgansLawIntentionContext {
            binary_expr,
            binary_op_type,
        } = applicable;
        let top_binary_expr = Self::get_topmost_binary_expr_with_same_op_type(ctx.db, &binary_expr);
        Self::apply_demorgan(ctx, &top_binary_expr, binary_op_type);
    }
}

impl DemorgansLawIntention {
    fn get_topmost_binary_expr_with_same_op_type(
        db: &RoverDb,
        expr: &PsiNode<RsBinaryExpr>,
    ) -> PsiNode<RsBinaryExpr> {
        let op = expr.binary_op(db).map(|binary_op| binary_op.op(db));
        match expr
            .parent(db)
            .and_then(|parent| parent.cast::<RsBinaryExpr>())
        {
            Some(parent) if parent.binary_op(db).map(|binary_op| binary_op.op(db)) == op => {
                Self::get_topmost_binary_expr_with_same_op_type(db, &parent)
            }
            _ => expr.clone(),
        }
    }

    fn apply_demorgan(
        ctx: &mut ActionContext<'_>,
        top_bin_expr: &PsiNode<RsBinaryExpr>,
        op_type: BinaryOperator,
    ) {
        let db = ctx.db;
        let Some(converted) = Self::convert_conjunction_expression(db, top_bin_expr, op_type)
        else {
            return;
        };

        let parent = top_bin_expr.parent(db).and_then(|parent| parent.parent(db));
        let (exp_string, expression_to_replace) = match parent {
            Some(parent) if parent.is_negation(db) => {
                let Some(expression_to_replace) = parent.cast::<RsExpr>() else {
                    return;
                };
                let converted_op_type =
                    if op_type == BinaryOperator::Bool(BoolOp::Logic(LogicOp::Or)) {
                        LogicOp::And
                    } else {
                        LogicOp::Or
                    };
                let can_omit_parens = parent.parent(db).is_none_or(|grand_parent| {
                    Self::can_omit_parens_for(db, &grand_parent, converted_op_type)
                });
                let exp_string = if can_omit_parens {
                    converted
                } else {
                    format!("({converted})")
                };
                (exp_string, expression_to_replace.syntax(db))
            }
            _ => (format!("!({converted})"), top_bin_expr.syntax(db)),
        };
        let Some(new_expr) = RsPsiFactory::new().try_create_expression(&exp_string) else {
            tracing::error!("cannot create an expression from `{exp_string}`");
            return;
        };

        let mut editor = SyntaxEditor::new(expression_to_replace.clone());
        editor.replace(expression_to_replace, new_expr.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot apply De Morgan's law: {error}");
        }
    }

    /// Whether the converted expression with operator `op_type` needs no parentheses as an
    /// operand of `element`.
    fn can_omit_parens_for(db: &RoverDb, element: &PsiNode<RsNode>, op_type: LogicOp) -> bool {
        let Some(binary_expr) = element.cast::<RsBinaryExpr>() else {
            return true;
        };
        match binary_expr.operator_type(db) {
            BinaryOperator::Bool(BoolOp::Logic(LogicOp::And)) => op_type == LogicOp::And,
            BinaryOperator::Bool(BoolOp::Logic(LogicOp::Or)) => true,
            _ => false,
        }
    }

    fn is_conjunction_expression(
        db: &RoverDb,
        expression: &PsiNode<RsExpr>,
        op_type: BinaryOperator,
    ) -> bool {
        expression
            .cast::<RsBinaryExpr>()
            .is_some_and(|binary_expr| binary_expr.operator_type(db) == op_type)
    }

    fn convert_leaf_expression(db: &RoverDb, condition: &PsiNode<RsExpr>) -> String {
        if condition.is_negation(db) {
            return condition
                .cast::<RsUnaryExpr>()
                .and_then(|unary| unary.expr(db))
                .map(|expr| expr.text(db))
                .unwrap_or_default();
        }

        if let Some(paren) = condition.cast::<RsParenExpr>() {
            let mut inner = paren.expr(db);
            let mut level = 1;
            while let Some(inner_paren) = inner.as_ref().and_then(|expr| expr.cast::<RsParenExpr>())
            {
                level += 1;
                inner = inner_paren.expr(db);
            }
            if let Some(binary_expr) = inner.and_then(|expr| expr.cast::<RsBinaryExpr>())
                && !matches!(
                    binary_expr.operator_type(db),
                    BinaryOperator::Bool(BoolOp::Logic(_))
                )
            {
                return format!(
                    "{}{}{}",
                    "(".repeat(level),
                    binary_expr.negate_to_string(db),
                    ")".repeat(level)
                );
            }
            return format!("!{}", condition.text(db));
        }

        match condition.cast::<RsBinaryExpr>() {
            Some(binary_expr) => binary_expr.negate_to_string(db),
            None => format!("!{}", condition.text(db)),
        }
    }

    fn convert_conjunction_expression(
        db: &RoverDb,
        exp: &PsiNode<RsBinaryExpr>,
        op_type: BinaryOperator,
    ) -> Option<String> {
        let convert = |operand: &PsiNode<RsExpr>| match operand.cast::<RsBinaryExpr>() {
            Some(binary_expr) if Self::is_conjunction_expression(db, operand, op_type) => {
                Self::convert_conjunction_expression(db, &binary_expr, op_type)
            }
            _ => Some(Self::convert_leaf_expression(db, operand)),
        };

        let lhs_text = convert(&exp.left(db)?)?;
        let rhs_text = convert(&exp.right(db)?)?;

        let flipped_conjunction = if exp.operator_type(db) == op_type {
            if op_type == BinaryOperator::Bool(BoolOp::Logic(LogicOp::And)) {
                "||".to_owned()
            } else {
                "&&".to_owned()
            }
        } else {
            exp.operator(db).text().to_owned()
        };

        Some(format!("{lhs_text} {flipped_conjunction} {rhs_text}"))
    }
}
