//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/surroundWith/expression/RsExpressionSurroundDescriptor.kt

use rover_base::text::TextSize;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;

use super::rs_with_if_exp_surrounder::RsWithIfExpSurrounder;
use super::rs_with_not_surrounder::RsWithNotSurrounder;
use super::rs_with_parentheses_surrounder::RsWithParenthesesSurrounder;
use super::rs_with_while_exp_surrounder::RsWithWhileExpSurrounder;
use crate::framework::{SurroundDescriptor, Surrounder};

static SURROUNDERS: [&dyn Surrounder; 4] = [
    &RsWithParenthesesSurrounder,
    &RsWithNotSurrounder,
    &RsWithIfExpSurrounder,
    &RsWithWhileExpSurrounder,
];

#[derive(Debug, Clone, Copy, Default)]
pub struct RsExpressionSurroundDescriptor;

impl SurroundDescriptor for RsExpressionSurroundDescriptor {
    fn get_elements_to_surround(
        &self,
        db: &RoverDb,
        file: &RsFileBase,
        start_offset: TextSize,
        end_offset: TextSize,
    ) -> Vec<PsiNode<RsNode>> {
        let _ = (db, file, start_offset, end_offset);
        todo!()
    }

    fn get_surrounders(&self) -> &[&'static dyn Surrounder] {
        &SURROUNDERS
    }

    fn is_exclusive(&self) -> bool {
        false
    }
}
