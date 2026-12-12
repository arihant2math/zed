//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/utils/RsBooleanExpUtils.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsBinaryExpr, RsCallExpr, RsExpr, RsLitExpr, RsParenExpr, RsPathExpr, RsUnaryExpr,
};

use crate::psi::element::{PsiElement, PsiNode};
use crate::psi::ext::RsExprRsBinaryExprExt;
use crate::psi::rs_psi_factory::RsPsiFactory;
use crate::types::consts::const_::{BinaryOperator, BoolOp, ComparisonOp, EqualityOp};

pub trait RsBooleanExpUtilsRsBinaryExprExt {
    /// The text of the negation of this expression: comparisons get the opposite operator,
    /// anything else is wrapped in `!(...)`.
    fn negate_to_string(&self, db: &RoverDb) -> String;
}

impl RsBooleanExpUtilsRsBinaryExprExt for PsiNode<RsBinaryExpr> {
    fn negate_to_string(&self, db: &RoverDb) -> String {
        let lhs = self.left(db).map(|left| left.text(db)).unwrap_or_default();
        let rhs = self
            .right(db)
            .map(|right| right.text(db))
            .unwrap_or_default();
        let op = match self.operator_type(db) {
            BinaryOperator::Bool(BoolOp::Equality(EqualityOp::Eq)) => Some("!="),
            BinaryOperator::Bool(BoolOp::Equality(EqualityOp::Excleq)) => Some("=="),
            BinaryOperator::Bool(BoolOp::Comparison(ComparisonOp::Gt)) => Some("<="),
            BinaryOperator::Bool(BoolOp::Comparison(ComparisonOp::Lt)) => Some(">="),
            BinaryOperator::Bool(BoolOp::Comparison(ComparisonOp::Gteq)) => Some("<"),
            BinaryOperator::Bool(BoolOp::Comparison(ComparisonOp::Lteq)) => Some(">"),
            _ => None,
        };
        match op {
            Some(op) => format!("{lhs} {op} {rhs}"),
            None => format!("!({})", self.text(db)),
        }
    }
}

pub trait RsBooleanExpUtilsPsiElementExt: PsiElement {
    /// Whether this is a `!expr` unary expression.
    fn is_negation(&self, db: &RoverDb) -> bool;

    /// The negation of this boolean expression: the operand of a negation (without
    /// parentheses), or a new expression created with `RsPsiFactory`.
    fn negate(&self, db: &RoverDb) -> RsExpr;
}

impl<T: PsiElement> RsBooleanExpUtilsPsiElementExt for T {
    fn is_negation(&self, db: &RoverDb) -> bool {
        self.psi()
            .cast::<RsUnaryExpr>()
            .is_some_and(|unary| unary.syntax_node(db).excl().is_some())
    }

    fn negate(&self, db: &RoverDb) -> RsExpr {
        let factory = RsPsiFactory::new();
        let psi = self.psi();
        let text = self.text(db);
        let wrapped = || factory.create_expression(&format!("!({text})"));

        if self.is_negation(db) {
            let inner = psi
                .cast::<RsUnaryExpr>()
                .and_then(|unary| unary.syntax_node(db).expr());
            return match inner {
                Some(RsExpr::ParenExpr(paren)) => paren.expr().unwrap_or(RsExpr::ParenExpr(paren)),
                Some(inner) => inner,
                None => {
                    tracing::error!("negation without an operand: `{text}`");
                    wrapped()
                }
            };
        }

        if let Some(binary) = psi.cast::<RsBinaryExpr>() {
            factory.create_expression(&binary.negate_to_string(db))
        } else if psi.cast::<RsParenExpr>().is_some()
            || psi.cast::<RsPathExpr>().is_some()
            || psi.cast::<RsCallExpr>().is_some()
        {
            factory.create_expression(&format!("!{text}"))
        } else if let Some(literal) = psi.cast::<RsLitExpr>() {
            let value = literal
                .syntax_node(db)
                .bool_literal()
                .map(|token| token.text().to_string());
            match value.as_deref() {
                Some("false") => factory.create_expression("true"),
                Some("true") => factory.create_expression("false"),
                _ => {
                    tracing::error!("negating a non-boolean literal: `{text}`");
                    wrapped()
                }
            }
        } else {
            wrapped()
        }
    }
}
