//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/ExprUtils.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{BinaryOperator, BoolOp, RsExprRsBinaryExprExt, unwrap_paren_exprs};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBinaryExpr, RsCondition, RsExpr, RsParenExpr};

/// `Some(true)` if the predicate holds for all items, `Some(false)` if it fails for some item
/// and `None` otherwise.
fn all_maybe<T>(items: &[T], predicate: impl FnMut(&T) -> Option<bool>) -> Option<bool> {
    let values: Vec<Option<bool>> = items.iter().map(predicate).collect();
    let nulls_true = values.iter().all(|value| value.unwrap_or(true));
    let nulls_false = values.iter().all(|value| value.unwrap_or(false));
    (nulls_true == nulls_false).then_some(nulls_true)
}

fn all_pure(db: &RoverDb, exprs: impl IntoIterator<Item = RsExpr>) -> Option<bool> {
    let exprs: Vec<PsiNode<RsExpr>> = exprs.into_iter().map(PsiNode::new).collect();
    all_maybe(&exprs, |expr| expr.is_pure(db))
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
        match self.syntax_node(db) {
            RsExpr::ArrayExpr(array) => {
                if array.semicolon().is_none() {
                    all_pure(db, array.expr_list())
                } else {
                    // `[expr; size]`: the size is a compile-time constant, so it is always pure
                    PsiNode::new(array.expr_list().next()?).is_pure(db)
                }
            }
            RsExpr::StructLiteral(literal) => {
                let body = literal.struct_literal_body();
                if body.as_ref().is_some_and(|body| body.dotdot().is_some()) {
                    // TODO: handle the update syntax (`Point { y: 0, z: 10, ..base }`)
                    return None;
                }
                let fields: Vec<Option<PsiNode<RsExpr>>> = body
                    .into_iter()
                    .flat_map(|body| body.struct_literal_field_list())
                    .map(|field| field.expr().map(PsiNode::new))
                    .collect();
                all_maybe(&fields, |expr| expr.as_ref()?.is_pure(db))
            }
            RsExpr::BinaryExpr(binary) => {
                let binary = PsiNode::<RsBinaryExpr>::new(binary);
                match binary.operator_type(db) {
                    BinaryOperator::Bool(BoolOp::Logic(_)) => all_pure(
                        db,
                        [binary.left(db), binary.right(db)]
                            .into_iter()
                            .flatten()
                            .map(|expr| expr.syntax_node(db)),
                    ),
                    _ => None,
                }
            }
            RsExpr::TupleExpr(tuple) => all_pure(db, tuple.expr_list()),
            RsExpr::DotExpr(dot) => {
                if dot.method_call().is_some() {
                    None
                } else {
                    PsiNode::new(dot.expr()?).is_pure(db)
                }
            }
            RsExpr::ParenExpr(paren) => Some(
                paren
                    .expr()
                    .is_some_and(|wrapped| PsiNode::new(wrapped).is_pure(db) == Some(true)),
            ),
            RsExpr::BreakExpr(_)
            | RsExpr::ContExpr(_)
            | RsExpr::RetExpr(_)
            | RsExpr::TryExpr(_) => Some(false),
            RsExpr::PathExpr(_) | RsExpr::LitExpr(_) | RsExpr::UnitExpr(_) => Some(true),
            _ => None,
        }
    }

    fn skip_paren_expr_up(&self, db: &RoverDb) -> PsiNode<RsExpr> {
        let mut element = self.clone();
        while let Some(parent) = element
            .parent(db)
            .and_then(|parent| parent.cast::<RsParenExpr>())
            .and_then(|parent| parent.cast::<RsExpr>())
        {
            element = parent;
        }
        element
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

#[cfg(test)]
mod tests {
    use super::all_maybe;

    #[test]
    fn all_maybe_combines_unknowns() {
        let check = |values: &[Option<bool>]| all_maybe(values, |value| *value);
        assert_eq!(check(&[]), Some(true));
        assert_eq!(check(&[Some(true), Some(true)]), Some(true));
        assert_eq!(check(&[Some(true), None]), None);
        assert_eq!(check(&[None, Some(false)]), Some(false));
        assert_eq!(check(&[Some(false), Some(true)]), Some(false));
    }
}
