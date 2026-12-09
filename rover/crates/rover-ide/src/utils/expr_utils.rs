//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/ExprUtils.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::unwrap_paren_exprs;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsCondition, RsExpr};

/// `Some(true)` if the predicate holds for all items, `Some(false)` if it fails for some item
/// and `None` otherwise.
fn all_maybe<T>(items: &[T], predicate: impl FnMut(&T) -> Option<bool>) -> Option<bool> {
    todo!()
}

pub trait ExprUtilsRsExprExt {
    /// Whether the expression is functionally pure (has no side effects and throws no errors):
    /// `Some(true)` if it is pure, `Some(false)` if it is not (has side effects or may panic),
    /// `None` if it is unknown.
    fn is_pure(&self, db: &RoverDb) -> Option<bool>;

    /// The outermost expression wrapping this one in parentheses only, i.e. the first one
    /// whose parent is not an `RsParenExpr`.
    fn skip_paren_expr_up(&self, db: &RoverDb) -> PsiNode<RsExpr>;
}

impl ExprUtilsRsExprExt for PsiNode<RsExpr> {
    fn is_pure(&self, db: &RoverDb) -> Option<bool> {
        todo!()
    }

    fn skip_paren_expr_up(&self, db: &RoverDb) -> PsiNode<RsExpr> {
        todo!()
    }
}

pub trait ExprUtilsRsConditionExt {
    /// The expression of the condition without surrounding parentheses.
    fn skip_paren_expr_down(&self, db: &RoverDb) -> Option<PsiNode<RsExpr>>;
}

impl ExprUtilsRsConditionExt for PsiNode<RsCondition> {
    fn skip_paren_expr_down(&self, db: &RoverDb) -> Option<PsiNode<RsExpr>> {
        let expr = self.syntax_node(db).expr()?;
        Some(unwrap_paren_exprs(db, &PsiNode::new(expr)))
    }
}
