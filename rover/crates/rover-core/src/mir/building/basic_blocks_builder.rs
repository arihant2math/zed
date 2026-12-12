//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/building/BasicBlocksBuilder.kt

use crate::mir::building::{BlockAnd, BlockAndExt};
use crate::mir::schemas::impls::MirBasicBlockImpl;

#[derive(Debug, Clone)]
pub struct BasicBlocksBuilder {
    basic_blocks: Vec<MirBasicBlockImpl>,
}

impl Default for BasicBlocksBuilder {
    fn default() -> Self {
        let mut builder = BasicBlocksBuilder {
            basic_blocks: Vec::new(),
        };
        builder.new(false);
        builder
    }
}

impl BasicBlocksBuilder {
    pub fn start_block(&self) -> BlockAnd<()> {
        self.basic_blocks[0].clone().and_unit()
    }

    #[allow(clippy::new_ret_no_self, clippy::wrong_self_convention)]
    pub fn new(&mut self, unwind: bool) -> MirBasicBlockImpl {
        let bb = MirBasicBlockImpl::new_default(self.basic_blocks.len(), unwind);
        self.basic_blocks.push(bb.clone());
        bb
    }

    pub fn build(&self) -> Vec<MirBasicBlockImpl> {
        self.basic_blocks.clone()
    }
}
