//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/dataflow/framework/Engine.kt

use crate::mir::schemas::impls::{MirBasicBlockImpl, MirBodyImpl};

use crate::mir::dataflow::framework::{Analysis, Results};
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

    pub fn iterate_to_fix_point(self) -> Results<'a, Domain> {
        todo!()
    }

    /// Reverse post order for [`Direction::Forward`]
    fn order_basic_blocks(&self) -> Vec<MirBasicBlockImpl> {
        todo!()
    }
}
