//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/impl/alignment.kt

use crate::formatter::RsAlignmentStrategy;
use crate::formatter::blocks::RsFmtBlock;

/// The alignment strategy a formatting block applies to its children.
pub trait AlignmentRsFmtBlockExt {
    fn get_alignment_strategy(&self) -> Box<dyn RsAlignmentStrategy>;
}

impl AlignmentRsFmtBlockExt for RsFmtBlock {
    fn get_alignment_strategy(&self) -> Box<dyn RsAlignmentStrategy> {
        todo!()
    }
}

pub trait AlignmentRsAlignmentStrategyExt {
    /// Restricts the strategy to children that are not delimiters of their block.
    fn align_unless_block_delim(self) -> Box<dyn RsAlignmentStrategy>;
}

impl AlignmentRsAlignmentStrategyExt for Box<dyn RsAlignmentStrategy> {
    fn align_unless_block_delim(self) -> Box<dyn RsAlignmentStrategy> {
        todo!()
    }
}
