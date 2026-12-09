//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/surroundWith/expression/RsWithNotSurrounder.kt

use rover_base::text::TextRange;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::PsiElementExt;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::TyKind;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsUnaryExpr};

use super::rs_expression_surrounder_base::RsExpressionSurrounderBase;
use crate::framework::ActionContext;

#[derive(Debug, Clone, Copy, Default)]
pub struct RsWithNotSurrounder;

impl RsExpressionSurrounderBase for RsWithNotSurrounder {
    type Expr = RsUnaryExpr;

    fn get_template_description(&self) -> String {
        "!(expr)".to_owned()
    }

    fn create_template(&self) -> RsUnaryExpr {
        let RsExpr::UnaryExpr(expr) = RsPsiFactory::new().create_expression("!(a)") else {
            unreachable!("invariant: `!(a)` is a unary expression");
        };
        expr
    }

    fn get_wrapped_expression(&self, expression: &RsUnaryExpr) -> RsExpr {
        let Some(RsExpr::ParenExpr(paren)) = expression.expr() else {
            unreachable!("invariant: the operand of the template is parenthesized");
        };
        paren
            .expr()
            .expect("invariant: the template contains an expression")
    }

    fn is_applicable_rs_expr(&self, db: &RoverDb, expression: &PsiNode<RsExpr>) -> bool {
        matches!(expression.type_(db).kind(), TyKind::Bool(_))
    }

    fn do_postprocess_and_get_selection_range(
        &self,
        _ctx: &mut ActionContext<'_>,
        expression: &PsiNode<RsNode>,
    ) -> Option<TextRange> {
        Some(TextRange::empty(expression.end_offset()))
    }
}
