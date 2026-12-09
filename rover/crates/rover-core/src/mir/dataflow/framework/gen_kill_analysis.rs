//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/dataflow/framework/GenKillAnalysis.kt

use crate::mir::schemas::impls::{MirBasicBlockImpl, MirBodyImpl};

use crate::mir::dataflow::framework::{Analysis, BitSet, Direction};
use crate::mir::schemas::{MirLocation, MirPlace, MirStatement, MirTerminator};

/// An [`Analysis`] over [`BitSet`] domain joined by union.
/// Every implementor is an `Analysis<BitSet>` through the blanket implementation below.
pub trait GenKillAnalysis {
    fn direction(&self) -> Direction;
    fn bottom_value(&self, body: &MirBodyImpl) -> BitSet;
    fn initialize_start_block(&self, body: &MirBodyImpl, state: &mut BitSet);

    fn apply_before_statement_effect(
        &self,
        _state: &mut BitSet,
        _statement: &MirStatement,
        _location: &MirLocation,
    ) {
    }

    fn apply_statement_effect(
        &self,
        state: &mut BitSet,
        statement: &MirStatement,
        location: &MirLocation,
    );

    fn apply_before_terminator_effect(
        &self,
        _state: &mut BitSet,
        _terminator: &MirTerminator<MirBasicBlockImpl>,
        _location: &MirLocation,
    ) {
    }

    fn apply_terminator_effect(
        &self,
        state: &mut BitSet,
        terminator: &MirTerminator<MirBasicBlockImpl>,
        location: &MirLocation,
    );

    fn apply_call_return_effect(
        &self,
        _state: &mut BitSet,
        _block: &MirBasicBlockImpl,
        _return_place: &MirPlace,
    ) {
    }
}

impl<T: GenKillAnalysis + ?Sized> Analysis<BitSet> for T {
    fn direction(&self) -> Direction {
        GenKillAnalysis::direction(self)
    }

    fn bottom_value(&self, body: &MirBodyImpl) -> BitSet {
        GenKillAnalysis::bottom_value(self, body)
    }

    fn initialize_start_block(&self, body: &MirBodyImpl, state: &mut BitSet) {
        GenKillAnalysis::initialize_start_block(self, body, state)
    }

    fn join(&self, state1: &mut BitSet, state2: &BitSet) -> bool {
        let old = state1.clone();
        state1.or(state2);
        *state1 != old
    }

    fn copy_state(&self, state: &BitSet) -> BitSet {
        state.clone()
    }

    fn apply_before_statement_effect(
        &self,
        state: &mut BitSet,
        statement: &MirStatement,
        location: &MirLocation,
    ) {
        GenKillAnalysis::apply_before_statement_effect(self, state, statement, location)
    }

    fn apply_statement_effect(
        &self,
        state: &mut BitSet,
        statement: &MirStatement,
        location: &MirLocation,
    ) {
        GenKillAnalysis::apply_statement_effect(self, state, statement, location)
    }

    fn apply_before_terminator_effect(
        &self,
        state: &mut BitSet,
        terminator: &MirTerminator<MirBasicBlockImpl>,
        location: &MirLocation,
    ) {
        GenKillAnalysis::apply_before_terminator_effect(self, state, terminator, location)
    }

    fn apply_terminator_effect(
        &self,
        state: &mut BitSet,
        terminator: &MirTerminator<MirBasicBlockImpl>,
        location: &MirLocation,
    ) {
        GenKillAnalysis::apply_terminator_effect(self, state, terminator, location)
    }

    fn apply_call_return_effect(
        &self,
        state: &mut BitSet,
        block: &MirBasicBlockImpl,
        return_place: &MirPlace,
    ) {
        GenKillAnalysis::apply_call_return_effect(self, state, block, return_place)
    }
}
