//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirLocation.kt

use crate::mir::schemas::impls::MirBasicBlockImpl;
use crate::mir::schemas::{MirBasicBlock, MirSourceInfo, MirStatement};

/// A position in a MIR body: the statement of `block` at `statement_index`, or its terminator
/// when `statement_index` equals the number of statements.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MirLocation<BB = MirBasicBlockImpl> {
    pub block: BB,
    pub statement_index: usize,
}

impl<BB> MirLocation<BB> {
    pub fn new(block: BB, statement_index: usize) -> MirLocation<BB> {
        MirLocation {
            block,
            statement_index,
        }
    }
}

impl<BB: MirBasicBlock> MirLocation<BB> {
    pub fn source(&self) -> MirSourceInfo {
        let statements = self.block.statements();
        match statements.get(self.statement_index) {
            Some(statement) => statement.source.clone(),
            None => self.block.terminator().source,
        }
    }

    /// `None` if the location corresponds to the terminator.
    pub fn statement(&self) -> Option<MirStatement> {
        self.block.statements().get(self.statement_index).cloned()
    }
}
