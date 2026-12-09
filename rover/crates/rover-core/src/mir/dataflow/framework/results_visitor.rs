//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/dataflow/framework/ResultsVisitor.kt

use crate::mir::schemas::impls::MirBasicBlockImpl;

use crate::mir::dataflow::framework::{Analysis, BitSet, Direction};
use crate::mir::schemas::{MirLocation, MirStatement, MirTerminator};

pub trait ResultsVisitor<FlowState> {
    fn visit_block_start(&mut self, _state: &FlowState, _block: &MirBasicBlockImpl) {}
    fn visit_block_end(&mut self, _state: &FlowState, _block: &MirBasicBlockImpl) {}

    fn visit_statement_before_primary_effect(
        &mut self,
        _state: &FlowState,
        _statement: &MirStatement,
        _location: &MirLocation,
    ) {
    }

    fn visit_statement_after_primary_effect(
        &mut self,
        _state: &FlowState,
        _statement: &MirStatement,
        _location: &MirLocation,
    ) {
    }

    fn visit_terminator_before_primary_effect(
        &mut self,
        _state: &FlowState,
        _terminator: &MirTerminator<MirBasicBlockImpl>,
        _location: &MirLocation,
    ) {
    }

    fn visit_terminator_after_primary_effect(
        &mut self,
        _state: &FlowState,
        _terminator: &MirTerminator<MirBasicBlockImpl>,
        _location: &MirLocation,
    ) {
    }
}

/// Things that can be visited by a [`ResultsVisitor`].
/// It exists so that we can visit the results of multiple dataflow analyses simultaneously.
pub trait ResultsVisitable<FlowState> {
    fn direction(&self) -> Direction;
    fn get_copy_of_block_state(&self, block: &MirBasicBlockImpl) -> FlowState;
    fn reconstruct_before_statement_effect(
        &self,
        state: &mut FlowState,
        statement: &MirStatement,
        location: &MirLocation,
    );
    fn reconstruct_statement_effect(
        &self,
        state: &mut FlowState,
        statement: &MirStatement,
        location: &MirLocation,
    );
    fn reconstruct_before_terminator_effect(
        &self,
        state: &mut FlowState,
        terminator: &MirTerminator<MirBasicBlockImpl>,
        location: &MirLocation,
    );
    fn reconstruct_terminator_effect(
        &self,
        state: &mut FlowState,
        terminator: &MirTerminator<MirBasicBlockImpl>,
        location: &MirLocation,
    );
}

/// A dataflow analysis that has converged to fixpoint.
pub struct Results<'a, Domain> {
    pub analysis: &'a dyn Analysis<Domain>,
    pub block_states: Vec<Domain>,
}

impl<'a, Domain> Results<'a, Domain> {
    pub fn new(analysis: &'a dyn Analysis<Domain>, block_states: Vec<Domain>) -> Self {
        Self {
            analysis,
            block_states,
        }
    }
}

impl<Domain> ResultsVisitable<Domain> for Results<'_, Domain> {
    fn direction(&self) -> Direction {
        self.analysis.direction()
    }

    fn get_copy_of_block_state(&self, block: &MirBasicBlockImpl) -> Domain {
        self.analysis.copy_state(&self.block_states[block.index()])
    }

    fn reconstruct_before_statement_effect(
        &self,
        state: &mut Domain,
        statement: &MirStatement,
        location: &MirLocation,
    ) {
        self.analysis
            .apply_before_statement_effect(state, statement, location)
    }

    fn reconstruct_statement_effect(
        &self,
        state: &mut Domain,
        statement: &MirStatement,
        location: &MirLocation,
    ) {
        self.analysis
            .apply_statement_effect(state, statement, location)
    }

    fn reconstruct_before_terminator_effect(
        &self,
        state: &mut Domain,
        terminator: &MirTerminator<MirBasicBlockImpl>,
        location: &MirLocation,
    ) {
        self.analysis
            .apply_before_terminator_effect(state, terminator, location)
    }

    fn reconstruct_terminator_effect(
        &self,
        state: &mut Domain,
        terminator: &MirTerminator<MirBasicBlockImpl>,
        location: &MirLocation,
    ) {
        self.analysis
            .apply_terminator_effect(state, terminator, location)
    }
}

pub struct BorrowCheckResults<'a> {
    uninits: Results<'a, BitSet>,
    borrows: Results<'a, BitSet>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    pub uninits: BitSet,
    pub borrows: BitSet,
}

impl<'a> BorrowCheckResults<'a> {
    pub fn new(uninits: Results<'a, BitSet>, borrows: Results<'a, BitSet>) -> Self {
        Self { uninits, borrows }
    }
}

impl ResultsVisitable<State> for BorrowCheckResults<'_> {
    fn direction(&self) -> Direction {
        Direction::Forward
    }

    fn get_copy_of_block_state(&self, block: &MirBasicBlockImpl) -> State {
        State {
            uninits: self.uninits.get_copy_of_block_state(block),
            borrows: self.borrows.get_copy_of_block_state(block),
        }
    }

    fn reconstruct_before_statement_effect(
        &self,
        state: &mut State,
        statement: &MirStatement,
        location: &MirLocation,
    ) {
        self.uninits
            .reconstruct_before_statement_effect(&mut state.uninits, statement, location);
        self.borrows
            .reconstruct_before_statement_effect(&mut state.borrows, statement, location);
    }

    fn reconstruct_statement_effect(
        &self,
        state: &mut State,
        statement: &MirStatement,
        location: &MirLocation,
    ) {
        self.uninits
            .reconstruct_statement_effect(&mut state.uninits, statement, location);
        self.borrows
            .reconstruct_statement_effect(&mut state.borrows, statement, location);
    }

    fn reconstruct_before_terminator_effect(
        &self,
        state: &mut State,
        terminator: &MirTerminator<MirBasicBlockImpl>,
        location: &MirLocation,
    ) {
        self.uninits
            .reconstruct_before_terminator_effect(&mut state.uninits, terminator, location);
        self.borrows
            .reconstruct_before_terminator_effect(&mut state.borrows, terminator, location);
    }

    fn reconstruct_terminator_effect(
        &self,
        state: &mut State,
        terminator: &MirTerminator<MirBasicBlockImpl>,
        location: &MirLocation,
    ) {
        self.uninits
            .reconstruct_terminator_effect(&mut state.uninits, terminator, location);
        self.borrows
            .reconstruct_terminator_effect(&mut state.borrows, terminator, location);
    }
}

/// Calls the corresponding method in [`ResultsVisitor`] for every location in a `MirBody`
/// with the dataflow state at that location.
pub fn visit_results(
    results: &BorrowCheckResults<'_>,
    blocks: &[MirBasicBlockImpl],
    visitor: &mut dyn ResultsVisitor<State>,
) {
    for block in blocks {
        results
            .direction()
            .visit_results_in_block(block, results, visitor);
    }
}
