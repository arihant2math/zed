//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/introduceVariable/impl.kt

use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::generated::nodes::{RsExpr, RsLambdaExpr, RsLetDecl};

use crate::framework::refactoring::RefactoringContext;
use crate::refactoring::{RsNameSuggestionsRsExprExt, SuggestedNames};

pub fn extract_expression(
    ctx: &mut RefactoringContext<'_>,
    expr: &PsiNode<RsExpr>,
    postfix_let: bool,
    command_name: &str,
) {
    todo!()
}

struct ExpressionReplacer<'a, 'ctx> {
    ctx: &'a mut RefactoringContext<'ctx>,
    psi_factory: RsPsiFactory,
    chosen_expr: PsiNode<RsExpr>,
    suggested_names: SuggestedNames,
}

impl<'a, 'ctx> ExpressionReplacer<'a, 'ctx> {
    fn new(
        ctx: &'a mut RefactoringContext<'ctx>,
        chosen_expr: PsiNode<RsExpr>,
    ) -> ExpressionReplacer<'a, 'ctx> {
        let suggested_names = chosen_expr.suggested_names(ctx.db);
        ExpressionReplacer {
            ctx,
            psi_factory: RsPsiFactory::new(),
            chosen_expr,
            suggested_names,
        }
    }

    fn replace_element_for_all_expr(
        &mut self,
        exprs: &[PsiNode<RsExpr>],
        postfix_let: bool,
        command_name: &str,
    ) {
        todo!()
    }

    /// Creates a let binding for the found expression.
    fn create_let(&self, name: &str) -> PsiNode<RsLetDecl> {
        todo!()
    }

    fn introduce_let(&mut self, anchor: &RsNode, let_: &PsiNode<RsLetDecl>) -> RsNode {
        todo!()
    }

    fn move_into_lambda_block_if_needed(
        &mut self,
        element: RsNode,
        lambda: Option<&PsiNode<RsLambdaExpr>>,
    ) -> Option<RsNode> {
        todo!()
    }
}

/// An anchor point is surrounding element before the block scope, which is used to scope the
/// insertion of the new let binding.
fn find_anchor(
    ctx: &RefactoringContext<'_>,
    exprs: &[PsiNode<RsExpr>],
    chosen_expr: &PsiNode<RsExpr>,
) -> Option<RsNode> {
    todo!()
}
