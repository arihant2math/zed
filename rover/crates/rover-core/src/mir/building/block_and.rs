//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/building/BlockAnd.kt

use crate::mir::schemas::impls::MirBasicBlockImpl;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockAnd<T> {
    pub block: MirBasicBlockImpl,
    pub elem: T,
}

impl<T> BlockAnd<T> {
    pub fn new(block: MirBasicBlockImpl, elem: T) -> BlockAnd<T> {
        BlockAnd { block, elem }
    }

    pub fn map<R>(self, transform: impl FnOnce(T) -> R) -> BlockAnd<R> {
        self.block.and(transform(self.elem))
    }
}

pub trait BlockAndExt {
    fn and<T>(self, elem: T) -> BlockAnd<T>;
    fn and_unit(self) -> BlockAnd<()>;
}

impl BlockAndExt for MirBasicBlockImpl {
    fn and<T>(self, elem: T) -> BlockAnd<T> {
        BlockAnd { block: self, elem }
    }

    fn and_unit(self) -> BlockAnd<()> {
        self.and(())
    }
}
