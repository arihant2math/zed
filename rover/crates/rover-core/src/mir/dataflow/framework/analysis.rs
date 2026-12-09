//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/dataflow/framework/Analysis.kt

use std::sync::Arc;

use crate::mir::dataflow::framework::{Direction, Engine};
use crate::mir::schemas::{MirBasicBlock, MirBody, MirLocation, MirPlace, MirStatement, MirTerminator};

pub trait Analysis<Domain> {
    fn direction(&self) -> Direction;
    fn bottom_value(&self, body: &dyn MirBody) -> Domain;
    fn initialize_start_block(&self, body: &dyn MirBody, state: &mut Domain);
    /// Joins `state2` into `state1`, returning `true` if `state1` has changed.
    fn join(&self, state1: &mut Domain, state2: &Domain) -> bool;
    fn copy_state(&self, state: &Domain) -> Domain;

    fn apply_before_statement_effect(
        &self,
        _state: &mut Domain,
        _statement: &MirStatement,
        _location: &MirLocation,
    ) {
    }

    fn apply_statement_effect(
        &self,
        state: &mut Domain,
        statement: &MirStatement,
        location: &MirLocation,
    );

    fn apply_before_terminator_effect(
        &self,
        _state: &mut Domain,
        _terminator: &MirTerminator<Arc<dyn MirBasicBlock>>,
        _location: &MirLocation,
    ) {
    }

    fn apply_terminator_effect(
        &self,
        state: &mut Domain,
        terminator: &MirTerminator<Arc<dyn MirBasicBlock>>,
        location: &MirLocation,
    );

    /// Updates the current dataflow state with the effect of a successful return from a [`MirTerminator::Call`].
    /// This is separate from [`Analysis::apply_terminator_effect`] to properly track state across unwind edges.
    fn apply_call_return_effect(
        &self,
        _state: &mut Domain,
        _block: &Arc<dyn MirBasicBlock>,
        _return_place: &MirPlace,
    ) {
    }

    fn into_engine<'a>(&'a self, body: &'a dyn MirBody) -> Engine<'a, Domain>
    where
        Self: Sized,
    {
        Engine::new(body, self)
    }
}
