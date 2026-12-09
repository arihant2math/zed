//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/surroundWith/expression/RsExpressionSurrounderBase.kt

use rover_base::text::TextRange;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsExpr;
use rover_syntax::red::SyntaxElement;

use crate::framework::{ActionContext, Surrounder};

/// A [`Surrounder`] that wraps the selected expression into the template expression of
/// type [`Self::Expr`]. The expression is moved to the place returned by
/// [`Self::get_wrapped_expression`].
pub trait RsExpressionSurrounderBase: Send + Sync {
    type Expr: AstNode;

    fn get_template_description(&self) -> String;

    fn create_template(&self) -> Self::Expr;

    fn get_wrapped_expression(&self, expression: &Self::Expr) -> RsExpr;

    fn is_applicable_rs_expr(&self, db: &RoverDb, expression: &PsiNode<RsExpr>) -> bool;

    fn do_postprocess_and_get_selection_range(
        &self,
        ctx: &mut ActionContext<'_>,
        expression: &PsiNode<RsNode>,
    ) -> Option<TextRange>;
}

impl<T: RsExpressionSurrounderBase> Surrounder for T {
    fn get_template_description(&self) -> String {
        RsExpressionSurrounderBase::get_template_description(self)
    }

    fn is_applicable(&self, db: &RoverDb, elements: &[SyntaxElement]) -> bool {
        target_expr(elements).is_some_and(|expression| self.is_applicable_rs_expr(db, &expression))
    }

    fn surround_elements(
        &self,
        ctx: &mut ActionContext<'_>,
        elements: &[SyntaxElement],
    ) -> Option<TextRange> {
        let _ = (ctx, elements);
        todo!()
    }
}

fn target_expr(elements: &[SyntaxElement]) -> Option<PsiNode<RsExpr>> {
    match elements {
        [element] => element
            .as_node()
            .cloned()
            .and_then(RsExpr::cast)
            .map(PsiNode::new),
        _ => None,
    }
}
