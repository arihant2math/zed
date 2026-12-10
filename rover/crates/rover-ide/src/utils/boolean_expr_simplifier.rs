//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/BooleanExprSimplifier.kt

use rover_core::macros::builtin::contains_cfg_macro_call;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{
    BinaryOperator, BoolOp, EqualityOp, LogicOp, RsExprRsBinaryExprExt, RsExprRsUnaryExprExt,
    UnaryOperator,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ty::Ty;
use rover_core::utils::RsBooleanExpUtilsPsiElementExt;
use rover_core::utils::evaluation::ConstExprEvaluatorRsExprExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsBinaryExpr, RsExpr, RsLitExpr, RsParenExpr, RsUnaryExpr};

pub struct BooleanExprSimplifier<'db> {
    pub db: &'db RoverDb,
    factory: RsPsiFactory,
}

impl<'db> BooleanExprSimplifier<'db> {
    pub fn new(db: &'db RoverDb) -> BooleanExprSimplifier<'db> {
        BooleanExprSimplifier {
            db,
            factory: RsPsiFactory::new(),
        }
    }

    /// Simplifies a boolean expression if it can.
    ///
    /// Returns `None` if `expr` cannot be simplified, the simplified expression otherwise.
    pub fn simplify(&self, expr: &PsiNode<RsExpr>) -> Option<RsExpr> {
        let db = self.db;
        if expr.cast::<RsLitExpr>().is_some() {
            return None;
        }

        if let Some(value) = BooleanExprSimplifier::eval(db, expr) {
            return Some(self.factory.create_expression(&value.to_string()));
        }

        if let Some(binary) = expr.cast::<RsBinaryExpr>() {
            let left = binary.left(db)?;
            let right = binary.right(db)?;
            let op = binary.operator_type(db);

            let lhs = self.simplify(&left).unwrap_or_else(|| left.syntax_node(db));
            let rhs = self
                .simplify(&right)
                .unwrap_or_else(|| right.syntax_node(db));

            return match (&lhs, &rhs) {
                (RsExpr::LitExpr(lhs), _) => self.simplify_binary_operation(op, lhs, &rhs),
                (_, RsExpr::LitExpr(rhs)) => self.simplify_binary_operation(op, rhs, &lhs),
                _ => {
                    let op_text = binary.binary_op(db)?.text(db);
                    Some(self.factory.create_expression(&format!(
                        "{} {} {}",
                        lhs.syntax().text(),
                        op_text,
                        rhs.syntax().text()
                    )))
                }
            };
        }

        if let Some(unary) = expr.cast::<RsUnaryExpr>() {
            let Some(paren) = unary.expr(db).and_then(|inner| inner.cast::<RsParenExpr>()) else {
                return Some(expr.syntax_node(db));
            };
            let interior = paren.expr(db);
            return match interior.and_then(|interior| interior.cast::<RsBinaryExpr>()) {
                Some(interior) if unary.operator_type(db) == UnaryOperator::Not => {
                    Some(interior.negate(db))
                }
                _ => None,
            };
        }

        if let Some(paren) = expr.cast::<RsParenExpr>() {
            let wrapped = paren.expr(db)?;
            let simplified = self.simplify(&wrapped)?;
            return Some(
                self.factory
                    .create_expression(&format!("({})", simplified.syntax().text())),
            );
        }

        None
    }

    fn simplify_binary_operation(
        &self,
        op: BinaryOperator,
        const_: &RsLitExpr,
        expr: &RsExpr,
    ) -> Option<RsExpr> {
        let literal = const_.bool_literal()?;
        let literal = literal.text();
        let expr_text = || expr.syntax().text();
        match op {
            BinaryOperator::Bool(BoolOp::Logic(LogicOp::And)) => Some(if literal == "false" {
                self.factory.create_expression("false")
            } else {
                expr.clone()
            }),
            BinaryOperator::Bool(BoolOp::Logic(LogicOp::Or)) => Some(if literal == "true" {
                self.factory.create_expression("true")
            } else {
                expr.clone()
            }),
            BinaryOperator::Bool(BoolOp::Equality(EqualityOp::Eq)) => Some(if literal == "false" {
                self.factory.create_expression(&format!("!{}", expr_text()))
            } else {
                expr.clone()
            }),
            BinaryOperator::Bool(BoolOp::Equality(EqualityOp::Excleq)) => {
                Some(if literal == "true" {
                    self.factory.create_expression(&format!("!{}", expr_text()))
                } else {
                    expr.clone()
                })
            }
            _ => None,
        }
    }

    pub fn can_be_simplified(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
        if expr.cast::<RsLitExpr>().is_some() {
            return false;
        }

        if BooleanExprSimplifier::can_be_evaluated(db, expr) {
            return true;
        }

        if let Some(binary) = expr.cast::<RsBinaryExpr>() {
            let (Some(left), Some(right)) = (binary.left(db), binary.right(db)) else {
                return false;
            };
            if matches!(
                binary.operator_type(db),
                BinaryOperator::Bool(BoolOp::Logic(_) | BoolOp::Equality(_))
            ) {
                if BooleanExprSimplifier::can_be_simplified(db, &left)
                    || BooleanExprSimplifier::can_be_simplified(db, &right)
                {
                    return true;
                }
                if BooleanExprSimplifier::can_be_evaluated(db, &left)
                    || BooleanExprSimplifier::can_be_evaluated(db, &right)
                {
                    return true;
                }
            }
            return false;
        }

        if let Some(paren) = expr.cast::<RsParenExpr>() {
            return paren
                .expr(db)
                .is_some_and(|wrapped| BooleanExprSimplifier::can_be_simplified(db, &wrapped));
        }

        if let Some(unary) = expr.cast::<RsUnaryExpr>() {
            if unary.operator_type(db) != UnaryOperator::Not {
                return false;
            }
            let Some(paren) = unary.expr(db).and_then(|inner| inner.cast::<RsParenExpr>()) else {
                return false;
            };
            let Some(binary) = paren
                .expr(db)
                .and_then(|interior| interior.cast::<RsBinaryExpr>())
            else {
                return false;
            };
            return binary.operator_type(db).is_comparison_or_eq();
        }

        false
    }

    fn can_be_evaluated(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
        BooleanExprSimplifier::eval(db, expr).is_some()
    }

    fn eval(db: &RoverDb, expr: &PsiNode<RsExpr>) -> Option<bool> {
        if contains_cfg_macro_call(db, expr) {
            return None;
        }
        expr.evaluate(db, &Ty::bool(), None).as_bool()
    }
}
