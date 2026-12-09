//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/surroundWith/expression/RsWithIfExpSurrounder.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::TyKind;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsExpr, RsIfExpr};

use super::rs_expression_surrounder_base::{
    RsExpressionSurrounderBase, delete_text, force_psi_postprocess_and_restore_element,
};
use crate::framework::ActionContext;

#[derive(Debug, Clone, Copy, Default)]
pub struct RsWithIfExpSurrounder;

impl RsExpressionSurrounderBase for RsWithIfExpSurrounder {
    type Expr = RsIfExpr;

    fn get_template_description(&self) -> String {
        RsBundle::message("action.if.expr.text", &[])
    }

    fn create_template(&self) -> RsIfExpr {
        let RsExpr::IfExpr(expr) = RsPsiFactory::new().create_expression("if a {stmt;}") else {
            unreachable!("invariant: the template is an if expression");
        };
        expr
    }

    fn get_wrapped_expression(&self, expression: &RsIfExpr) -> RsExpr {
        expression
            .condition()
            .and_then(|condition| condition.expr())
            .expect("invariant: the template contains a condition")
    }

    fn is_applicable_rs_expr(&self, db: &RoverDb, expression: &PsiNode<RsExpr>) -> bool {
        matches!(expression.type_(db).kind(), TyKind::Bool(_))
    }

    fn do_postprocess_and_get_selection_range(
        &self,
        ctx: &mut ActionContext<'_>,
        expression: &PsiNode<RsNode>,
    ) -> Option<TextRange> {
        let db = ctx.db;
        let file_id = expression.file_id()?;
        RsIfExpr::cast(expression.syntax(db))?.block()?;
        let block =
            force_psi_postprocess_and_restore_element::<RsIfExpr>(ctx, expression)?.block()?;
        let rbrace = block.rbrace().expect("Incomplete block in if surrounder");
        let lbrace = block.lbrace().expect("Incomplete block in if surrounder");

        let offset = lbrace.text_range().end();
        delete_text(
            ctx,
            file_id,
            TextRange::new(offset, rbrace.text_range().start()),
        );
        Some(TextRange::empty(offset))
    }
}
