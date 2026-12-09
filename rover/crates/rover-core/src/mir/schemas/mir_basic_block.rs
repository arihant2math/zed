//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirBasicBlock.kt

use std::fmt;
use std::hash::Hash;

use crate::mir::schemas::{MirLocation, MirStatement, MirTerminator};
use crate::mir::with_index::WithIndex;

/// A basic block of a MIR body. Blocks are cheap handles compared by identity, so terminators
/// and locations refer to them directly.
pub trait MirBasicBlock: WithIndex + Clone + Eq + Hash + fmt::Debug + Send + Sync {
    fn statements(&self) -> Vec<MirStatement>;

    fn terminator(&self) -> MirTerminator<Self>;

    fn unwind(&self) -> bool;

    fn terminator_location(&self) -> MirLocation<Self> {
        MirLocation::new(self.clone(), self.statements().len())
    }
}
