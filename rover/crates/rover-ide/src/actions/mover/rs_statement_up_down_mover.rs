//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/mover/RsStatementUpDownMover.kt

use rover_core::psi::ext::PsiElementSyntaxTokenExt;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::{RsBlock, RsExpr, RsExprStmt, SyntaxKind};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{RS_COMMENTS, token_set_of};

use super::rs_line_mover::{
    RangeEndpoint, RsLineMover, UpDownMoverTestMarks, is_moving_out_of_block_expr_inside_arg_list,
    is_moving_out_of_function_body, is_moving_out_of_match_arm_block,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsStatementUpDownMover;

impl RsStatementUpDownMover {
    const MOVABLE_ITEMS: TokenSet = token_set_of(&[
        SyntaxKind::STMT,
        SyntaxKind::EXPR_STMT,
        SyntaxKind::EMPTY_STMT,
        SyntaxKind::LET_DECL,
    ]);

    pub fn is_movable_element(element: &SyntaxElement) -> bool {
        Self::MOVABLE_ITEMS.contains(element.kind())
            || Self::is_block_expr(element)
            || Self::is_comment(element)
    }

    fn is_block_expr(element: &SyntaxElement) -> bool {
        RsExpr::can_cast(element.kind())
            && element
                .parent()
                .is_some_and(|it| RsBlock::can_cast(it.kind()))
    }

    fn is_comment(element: &SyntaxElement) -> bool {
        RS_COMMENTS.contains(element.kind())
    }

    fn get_closest_block(element: &SyntaxElement, down: bool) -> Option<RsBlock> {
        let node = element.as_node()?;
        if node.kind() == SyntaxKind::EXPR_STMT.raw() {
            let expr = RsExprStmt::cast(node.clone())?.expr()?;
            return Self::get_closest_block(&expr.syntax().clone().into(), down);
        }
        match RsExpr::cast(node.clone())? {
            RsExpr::WhileExpr(expr) => expr.block(),
            RsExpr::LoopExpr(expr) => expr.block(),
            RsExpr::ForExpr(expr) => expr.block(),
            RsExpr::BlockExpr(expr) => expr.block(),
            RsExpr::IfExpr(expr) => {
                if down {
                    expr.block()
                } else {
                    expr.else_branch()
                        .and_then(|it| it.block())
                        .or_else(|| expr.block())
                }
            }
            RsExpr::LambdaExpr(expr) => {
                let body = expr.expr()?;
                Self::get_closest_block(&body.syntax().clone().into(), down)
            }
            _ => None,
        }
    }
}

impl RsLineMover for RsStatementUpDownMover {
    fn find_movable_ancestor(
        &self,
        psi: &SyntaxElement,
        _endpoint: RangeEndpoint,
    ) -> Option<SyntaxElement> {
        let mut current = Some(psi.clone());
        while let Some(element) = current {
            if Self::is_movable_element(&element) {
                return Some(element);
            }
            current = element.parent().map(SyntaxElement::from);
        }
        None
    }

    fn find_target_element(&self, sibling: &SyntaxElement, down: bool) -> Option<SyntaxElement> {
        if is_moving_out_of_function_body(sibling, down)
            || is_moving_out_of_match_arm_block(sibling, down)
            || is_moving_out_of_block_expr_inside_arg_list(sibling, down)
        {
            UpDownMoverTestMarks::MOVE_OUT_OF_BODY.hit();
            return None;
        }
        let Some(block) = Self::get_closest_block(sibling, down) else {
            return Some(sibling.clone());
        };
        let brace = if down { block.lbrace() } else { block.rbrace() };
        brace.map(SyntaxElement::from)
    }

    fn find_target_whitespace(&self, sibling: &SyntaxElement, down: bool) -> Option<SyntaxToken> {
        let whitespace = if down {
            sibling.prev_sibling_or_token()
        } else {
            sibling.next_sibling_or_token()
        }?
        .into_token()
        .filter(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw())?;
        // if there is multi-line whitespace between source and target, it should not be jumped over
        whitespace.is_multi_line().then_some(whitespace)
    }
}
