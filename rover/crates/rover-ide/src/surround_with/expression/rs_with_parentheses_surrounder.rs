//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/surroundWith/expression/RsWithParenthesesSurrounder.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::PsiElementExt;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsParenExpr};

use super::rs_expression_surrounder_base::RsExpressionSurrounderBase;
use crate::framework::ActionContext;

#[derive(Debug, Clone, Copy, Default)]
pub struct RsWithParenthesesSurrounder;

impl RsExpressionSurrounderBase for RsWithParenthesesSurrounder {
    type Expr = RsParenExpr;

    fn get_template_description(&self) -> String {
        RsBundle::message("action.expr.text", &[])
    }

    fn create_template(&self) -> RsParenExpr {
        let RsExpr::ParenExpr(expr) = RsPsiFactory::new().create_expression("(a)") else {
            unreachable!("invariant: `(a)` is a parenthesized expression");
        };
        expr
    }

    fn get_wrapped_expression(&self, expression: &RsParenExpr) -> RsExpr {
        expression
            .expr()
            .expect("invariant: the template contains an expression")
    }

    fn is_applicable_rs_expr(&self, _db: &RoverDb, _expression: &PsiNode<RsExpr>) -> bool {
        true
    }

    fn do_postprocess_and_get_selection_range(
        &self,
        _ctx: &mut ActionContext<'_>,
        expression: &PsiNode<RsNode>,
    ) -> Option<TextRange> {
        Some(TextRange::empty(expression.end_offset()))
    }
}
