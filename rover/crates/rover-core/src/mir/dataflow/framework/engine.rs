//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/dataflow/framework/Engine.kt

use crate::mir::schemas::impls::{MirBasicBlockImpl, MirBodyImpl};

use crate::mir::dataflow::framework::{Analysis, Direction, Results, UtilsMirBodyExt, WorkQueue};
use crate::mir::schemas::MirBody;

/// A solver for dataflow problems.
pub struct Engine<'a, Domain> {
    body: &'a MirBodyImpl,
    analysis: &'a dyn Analysis<Domain>,
    block_states: Vec<Domain>,
}

impl<'a, Domain> Engine<'a, Domain> {
    pub fn new(body: &'a MirBodyImpl, analysis: &'a dyn Analysis<Domain>) -> Self {
        let mut block_states: Vec<Domain> = body
            .basic_blocks()
            .iter()
            .map(|_| analysis.bottom_value(body))
            .collect();
        if let Some(start_state) = block_states.first_mut() {
            analysis.initialize_start_block(body, start_state);
        }
        Self {
            body,
            analysis,
            block_states,
        }
    }

    pub fn iterate_to_fix_point(mut self) -> Results<'a, Domain> {
        let analysis = self.analysis;
        let direction = analysis.direction();
        let mut dirty_queue = WorkQueue::new(self.body.basic_blocks().len());
        for block in self.order_basic_blocks() {
            dirty_queue.insert(block);
        }

        while let Some(block) = dirty_queue.pop() {
            let mut block_state = analysis.copy_state(&self.block_states[block.index()]);
            direction.apply_effects_in_block(analysis, &mut block_state, &block);
            let block_states = &mut self.block_states;
            direction.join_state_into_successors_of(
                analysis,
                &mut block_state,
                &block,
                &mut |target, target_state| {
                    let changed = analysis.join(&mut block_states[target.index()], target_state);
                    if changed {
                        dirty_queue.insert(target.clone());
                    }
                },
            );
        }
        Results::new(analysis, self.block_states)
    }

    /// Reverse post order for [`Direction::Forward`]
    fn order_basic_blocks(&self) -> Vec<MirBasicBlockImpl> {
        let mut result = self.body.get_basic_blocks_in_post_order();
        match self.analysis.direction() {
            Direction::Forward => result.reverse(),
        }
        result
    }
}
