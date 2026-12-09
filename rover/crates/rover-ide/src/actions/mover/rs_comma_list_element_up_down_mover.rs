//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/mover/RsCommaListElementUpDownMover.kt

use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::SyntaxElement;

use super::rs_line_mover::{
    MoveInfo, RangeEndpoint, RsLineMover, UpDownMoverTestMarks, first_non_white_element,
    is_moving_out_of_brace_block, is_moving_out_of_bracket_block, is_moving_out_of_paren_block,
};
use crate::framework::editor::Editor;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsCommaListElementUpDownMover;

impl RsCommaListElementUpDownMover {
    fn find_list_element(psi: &SyntaxElement) -> Option<SyntaxElement> {
        todo!()
    }
}

impl RsLineMover for RsCommaListElementUpDownMover {
    fn find_movable_ancestor(
        &self,
        psi: &SyntaxElement,
        endpoint: RangeEndpoint,
    ) -> Option<SyntaxElement> {
        if psi.kind() == SyntaxKind::MATCH_ARM.raw() {
            return None;
        }
        if endpoint == RangeEndpoint::End && psi.kind() == SyntaxKind::COMMA.raw() {
            Self::find_list_element(&psi.prev_sibling_or_token()?)
        } else {
            Self::find_list_element(psi)
        }
    }

    fn fixup_sibling(&self, sibling: &SyntaxElement, down: bool) -> Option<SyntaxElement> {
        if sibling.kind() == SyntaxKind::COMMA.raw() {
            first_non_white_element(
                if down {
                    sibling.next_sibling_or_token()
                } else {
                    sibling.prev_sibling_or_token()
                },
                down,
            )
        } else {
            Some(sibling.clone())
        }
    }

    fn find_target_element(&self, sibling: &SyntaxElement, down: bool) -> Option<SyntaxElement> {
        if is_moving_out_of_paren_block(sibling, down)
            || is_moving_out_of_brace_block(sibling, down)
            || is_moving_out_of_bracket_block(sibling, down)
        {
            UpDownMoverTestMarks::MOVE_OUT_OF_BLOCK.hit();
            return None;
        }
        Some(sibling.clone())
    }

    fn before_move(&self, db: &RoverDb, editor: &mut Editor, info: &mut MoveInfo, down: bool) {
        todo!()
    }
}
