//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/surroundWith/expression/RsExpressionSurroundDescriptor.kt

use rover_base::text::TextSize;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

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
        file: &RsFile,
        start_offset: TextSize,
        end_offset: TextSize,
    ) -> Vec<SyntaxElement> {
        let _ = (db, file, start_offset, end_offset);
        todo!()
    }

    fn get_surrounders(&self) -> &'static [&'static dyn Surrounder] {
        &SURROUNDERS
    }

    fn is_exclusive(&self) -> bool {
        false
    }
}
