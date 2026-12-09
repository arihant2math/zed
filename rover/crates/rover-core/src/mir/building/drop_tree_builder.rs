//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/building/DropTreeBuilder.kt

use crate::mir::building::BasicBlocksBuilder;
use crate::mir::schemas::impls::MirBasicBlockImpl;

pub trait DropTreeBuilder {
    fn make_block(&mut self) -> MirBasicBlockImpl;
    fn add_entry(&mut self, from: &MirBasicBlockImpl, to: &MirBasicBlockImpl);
}

pub struct ExitScopes<'a> {
    basic_blocks: &'a mut BasicBlocksBuilder,
}

impl<'a> ExitScopes<'a> {
    pub fn new(basic_blocks: &'a mut BasicBlocksBuilder) -> ExitScopes<'a> {
        ExitScopes { basic_blocks }
    }
}

impl DropTreeBuilder for ExitScopes<'_> {
    fn make_block(&mut self) -> MirBasicBlockImpl {
        self.basic_blocks.new(false)
    }

    fn add_entry(&mut self, from: &MirBasicBlockImpl, to: &MirBasicBlockImpl) {
        from.terminate_with_goto(to.clone(), None);
    }
}

pub struct Unwind<'a> {
    basic_blocks: &'a mut BasicBlocksBuilder,
}

impl<'a> Unwind<'a> {
    pub fn new(basic_blocks: &'a mut BasicBlocksBuilder) -> Unwind<'a> {
        Unwind { basic_blocks }
    }
}

impl DropTreeBuilder for Unwind<'_> {
    fn make_block(&mut self) -> MirBasicBlockImpl {
        self.basic_blocks.new(true)
    }

    fn add_entry(&mut self, from: &MirBasicBlockImpl, to: &MirBasicBlockImpl) {
        from.unwind_terminator_to(to.clone());
    }
}
