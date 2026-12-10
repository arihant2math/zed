//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/dataflow/framework/Direction.kt

use crate::mir::schemas::impls::MirBasicBlockImpl;
use crate::mir::schemas::{MirBasicBlock, MirLocation, MirTerminatorKind};

use crate::mir::dataflow::framework::{Analysis, ResultsVisitable, ResultsVisitor};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Forward,
}

impl Direction {
    pub fn apply_effects_in_block<Domain>(
        &self,
        analysis: &dyn Analysis<Domain>,
        state: &mut Domain,
        block: &MirBasicBlockImpl,
    ) {
        match self {
            Direction::Forward => Forward.apply_effects_in_block(analysis, state, block),
        }
    }

    pub fn join_state_into_successors_of<Domain>(
        &self,
        analysis: &dyn Analysis<Domain>,
        exit_state: &mut Domain,
        block: &MirBasicBlockImpl,
        propagate: &mut dyn FnMut(&MirBasicBlockImpl, &Domain),
    ) {
        match self {
            Direction::Forward => {
                Forward.join_state_into_successors_of(analysis, exit_state, block, propagate)
            }
        }
    }

    pub fn visit_results_in_block<FlowState>(
        &self,
        block: &MirBasicBlockImpl,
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
        block: &MirBasicBlockImpl,
    ) {
        for (index, statement) in block.statements().iter().enumerate() {
            let location = MirLocation::new(block.clone(), index);
            analysis.apply_before_statement_effect(state, statement, &location);
            analysis.apply_statement_effect(state, statement, &location);
        }

        let terminator = block.terminator();
        let terminator_location = block.terminator_location();
        analysis.apply_before_terminator_effect(state, &terminator, &terminator_location);
        analysis.apply_terminator_effect(state, &terminator, &terminator_location);
    }

    pub fn join_state_into_successors_of<Domain>(
        &self,
        analysis: &dyn Analysis<Domain>,
        exit_state: &mut Domain,
        block: &MirBasicBlockImpl,
        propagate: &mut dyn FnMut(&MirBasicBlockImpl, &Domain),
    ) {
        let terminator = block.terminator();
        match &terminator.kind {
            MirTerminatorKind::Return
            | MirTerminatorKind::Resume
            | MirTerminatorKind::Unreachable => {}
            MirTerminatorKind::Goto { target } => propagate(target, exit_state),
            MirTerminatorKind::Assert { target, unwind, .. }
            | MirTerminatorKind::Drop { target, unwind, .. } => {
                if let Some(unwind) = unwind {
                    propagate(unwind, exit_state);
                }
                propagate(target, exit_state);
            }
            MirTerminatorKind::FalseUnwind {
                real_target,
                unwind,
            } => {
                if let Some(unwind) = unwind {
                    propagate(unwind, exit_state);
                }
                propagate(real_target, exit_state);
            }
            MirTerminatorKind::FalseEdge {
                real_target,
                imaginary_target,
            } => {
                propagate(real_target, exit_state);
                if let Some(imaginary_target) = imaginary_target {
                    propagate(imaginary_target, exit_state);
                }
            }
            MirTerminatorKind::SwitchInt { targets, .. } => {
                for target in targets.targets() {
                    propagate(target, exit_state);
                }
            }
            MirTerminatorKind::Call {
                destination,
                target,
                unwind,
                ..
            } => {
                if let Some(unwind) = unwind {
                    propagate(unwind, exit_state);
                }
                if let Some(target) = target {
                    analysis.apply_call_return_effect(exit_state, block, destination);
                    propagate(target, exit_state);
                }
            }
        }
    }

    pub fn visit_results_in_block<FlowState>(
        &self,
        block: &MirBasicBlockImpl,
        results: &dyn ResultsVisitable<FlowState>,
        visitor: &mut dyn ResultsVisitor<FlowState>,
    ) {
        let mut state = results.get_copy_of_block_state(block);
        visitor.visit_block_start(&state, block);
        for (index, statement) in block.statements().iter().enumerate() {
            let location = MirLocation::new(block.clone(), index);
            results.reconstruct_before_statement_effect(&mut state, statement, &location);
            visitor.visit_statement_before_primary_effect(&state, statement, &location);
            results.reconstruct_statement_effect(&mut state, statement, &location);
            visitor.visit_statement_after_primary_effect(&state, statement, &location);
        }

        let terminator = block.terminator();
        let terminator_location = block.terminator_location();
        results.reconstruct_before_terminator_effect(&mut state, &terminator, &terminator_location);
        visitor.visit_terminator_before_primary_effect(&state, &terminator, &terminator_location);
        results.reconstruct_terminator_effect(&mut state, &terminator, &terminator_location);
        visitor.visit_terminator_after_primary_effect(&state, &terminator, &terminator_location);

        visitor.visit_block_end(&state, block);
    }
}

impl From<Forward> for Direction {
    fn from(_: Forward) -> Self {
        Direction::Forward
    }
}
