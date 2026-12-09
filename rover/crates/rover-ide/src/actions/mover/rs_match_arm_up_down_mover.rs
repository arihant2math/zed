//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/mover/RsMatchArmUpDownMover.kt

use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use super::rs_line_mover::{
    MoveInfo, RangeEndpoint, RsLineMover, UpDownMoverTestMarks, is_moving_out_of_brace_block,
};
use super::rs_statement_up_down_mover::RsStatementUpDownMover;
use crate::framework::editor::Editor;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsMatchArmUpDownMover;

impl RsLineMover for RsMatchArmUpDownMover {
    fn find_movable_ancestor(
        &self,
        psi: &SyntaxElement,
        _endpoint: RangeEndpoint,
    ) -> Option<SyntaxElement> {
        todo!()
    }

    fn can_apply(
        &self,
        first_movable_element: &SyntaxElement,
        second_movable_element: &SyntaxElement,
    ) -> bool {
        todo!()
    }

    fn find_target_element(&self, sibling: &SyntaxElement, down: bool) -> Option<SyntaxElement> {
        if is_moving_out_of_brace_block(sibling, down) {
            UpDownMoverTestMarks::MOVE_OUT_OF_MATCH.hit();
            return None;
        }
        Some(sibling.clone())
    }

    fn before_move(&self, db: &RoverDb, editor: &mut Editor, info: &mut MoveInfo, down: bool) {
        todo!()
    }
}
