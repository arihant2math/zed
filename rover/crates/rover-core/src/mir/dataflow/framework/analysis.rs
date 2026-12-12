//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/dataflow/framework/Analysis.kt

use crate::mir::schemas::impls::{MirBasicBlockImpl, MirBodyImpl};

use crate::mir::dataflow::framework::{Direction, Engine};
use crate::mir::schemas::{MirLocation, MirPlace, MirStatement, MirTerminator};

pub trait Analysis<Domain> {
    fn direction(&self) -> Direction;
    fn bottom_value(&self, body: &MirBodyImpl) -> Domain;
    fn initialize_start_block(&self, body: &MirBodyImpl, state: &mut Domain);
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
        _terminator: &MirTerminator<MirBasicBlockImpl>,
        _location: &MirLocation,
    ) {
    }

    fn apply_terminator_effect(
        &self,
        state: &mut Domain,
        terminator: &MirTerminator<MirBasicBlockImpl>,
        location: &MirLocation,
    );

    /// Updates the current dataflow state with the effect of a successful return from a [`MirTerminator::Call`].
    /// This is separate from [`Analysis::apply_terminator_effect`] to properly track state across unwind edges.
    fn apply_call_return_effect(
        &self,
        _state: &mut Domain,
        _block: &MirBasicBlockImpl,
        _return_place: &MirPlace,
    ) {
    }

    #[allow(clippy::wrong_self_convention)]
    fn into_engine<'a>(&'a self, body: &'a MirBodyImpl) -> Engine<'a, Domain>
    where
        Self: Sized,
    {
        Engine::new(body, self)
    }
}
