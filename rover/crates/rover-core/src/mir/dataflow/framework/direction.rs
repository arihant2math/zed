//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/dataflow/framework/Direction.kt

use std::sync::Arc;

use crate::mir::dataflow::framework::{Analysis, ResultsVisitable, ResultsVisitor};
use crate::mir::schemas::MirBasicBlock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Forward,
}

impl Direction {
    pub fn apply_effects_in_block<Domain>(
        &self,
        analysis: &dyn Analysis<Domain>,
        state: &mut Domain,
        block: &Arc<dyn MirBasicBlock>,
    ) {
        match self {
            Direction::Forward => Forward.apply_effects_in_block(analysis, state, block),
        }
    }

    pub fn join_state_into_successors_of<Domain>(
        &self,
        analysis: &dyn Analysis<Domain>,
        exit_state: &mut Domain,
        block: &Arc<dyn MirBasicBlock>,
        propagate: &mut dyn FnMut(&Arc<dyn MirBasicBlock>, &Domain),
    ) {
        match self {
            Direction::Forward => {
                Forward.join_state_into_successors_of(analysis, exit_state, block, propagate)
            }
        }
    }

    pub fn visit_results_in_block<FlowState>(
        &self,
        block: &Arc<dyn MirBasicBlock>,
        results: &dyn ResultsVisitable<FlowState>,
        visitor: &mut dyn ResultsVisitor<FlowState>,
    ) {
        match self {
            Direction::Forward => Forward.visit_results_in_block(block, results, visitor),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Forward;

impl Forward {
    pub fn apply_effects_in_block<Domain>(
        &self,
        analysis: &dyn Analysis<Domain>,
        state: &mut Domain,
        block: &Arc<dyn MirBasicBlock>,
    ) {
        todo!()
    }

    pub fn join_state_into_successors_of<Domain>(
        &self,
        analysis: &dyn Analysis<Domain>,
        exit_state: &mut Domain,
        block: &Arc<dyn MirBasicBlock>,
        propagate: &mut dyn FnMut(&Arc<dyn MirBasicBlock>, &Domain),
    ) {
        todo!()
    }

    pub fn visit_results_in_block<FlowState>(
        &self,
        block: &Arc<dyn MirBasicBlock>,
        results: &dyn ResultsVisitable<FlowState>,
        visitor: &mut dyn ResultsVisitor<FlowState>,
    ) {
        todo!()
    }
}

impl From<Forward> for Direction {
    fn from(_: Forward) -> Self {
        Direction::Forward
    }
}
