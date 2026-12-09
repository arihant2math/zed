//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/surroundWith/statement/RsStatementsSurroundDescriptor.kt

use rover_base::text::TextSize;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::surround_with::statement::rs_statements_surrounder_base::Surrounder;
use crate::surround_with::statement::rs_with_block_surrounder::RsWithBlockSurrounder;
use crate::surround_with::statement::rs_with_for_surrounder::RsWithForSurrounder;
use crate::surround_with::statement::rs_with_if_surrounder::RsWithIfSurrounder;
use crate::surround_with::statement::rs_with_loop_surrounder::RsWithLoopSurrounder;
use crate::surround_with::statement::rs_with_while_surrounder::RsWithWhileSurrounder;
use crate::utils::search_by_offset::find_statements_in_range;

static SURROUNDERS: [&dyn Surrounder; 5] = [
    &RsWithBlockSurrounder,
    &RsWithLoopSurrounder,
    &RsWithWhileSurrounder,
    &RsWithIfSurrounder,
    &RsWithForSurrounder,
];

/// Describes the elements a group of surrounders applies to, IntelliJ's `SurroundDescriptor`.
pub trait SurroundDescriptor: Send + Sync {
    fn elements_to_surround(
        &self,
        db: &RoverDb,
        file: &RsFile,
        start_offset: TextSize,
        end_offset: TextSize,
    ) -> Vec<SyntaxElement>;

    fn surrounders(&self) -> &'static [&'static dyn Surrounder];

    fn is_exclusive(&self) -> bool;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RsStatementsSurroundDescriptor;

impl SurroundDescriptor for RsStatementsSurroundDescriptor {
    fn elements_to_surround(
        &self,
        db: &RoverDb,
        file: &RsFile,
        start_offset: TextSize,
        end_offset: TextSize,
    ) -> Vec<SyntaxElement> {
        find_statements_in_range(db, file, start_offset, end_offset)
    }

    fn surrounders(&self) -> &'static [&'static dyn Surrounder] {
        &SURROUNDERS
    }

    fn is_exclusive(&self) -> bool {
        false
    }
}
