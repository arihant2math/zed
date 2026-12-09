//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/utils/RsBooleanExpUtils.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBinaryExpr, RsExpr, RsUnaryExpr};

use crate::psi::element::{PsiElement, PsiNode};

pub trait RsBooleanExpUtilsRsBinaryExprExt {
    /// The text of the negation of this expression: comparisons get the opposite operator,
    /// anything else is wrapped in `!(...)`.
    fn negate_to_string(&self, db: &RoverDb) -> String;
}

impl RsBooleanExpUtilsRsBinaryExprExt for PsiNode<RsBinaryExpr> {
    fn negate_to_string(&self, db: &RoverDb) -> String {
        todo!()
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
        todo!()
    }
}
