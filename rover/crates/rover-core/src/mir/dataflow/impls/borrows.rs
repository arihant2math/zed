//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/dataflow/impls/Borrows.kt

use crate::mir::schemas::impls::MirBodyImpl;
use std::sync::Arc;

use rustc_hash::FxHashMap;

use crate::mir::dataflow::framework::{
    BitSet, BorrowData, BorrowSet, Direction, GenKillAnalysis, LocalsStateAtExit,
};
use crate::mir::schemas::impls::MirBasicBlockImpl;
use crate::mir::schemas::{MirLocation, MirPlace, MirStatement, MirTerminator};

pub struct Borrows {
    borrow_set: Arc<BorrowSet>,
    borrows_out_of_scope_at_location: FxHashMap<MirLocation, Vec<BorrowData>>,
}

impl Borrows {
    pub fn new(
        borrow_set: Arc<BorrowSet>,
        borrows_out_of_scope_at_location: FxHashMap<MirLocation, Vec<BorrowData>>,
    ) -> Self {
        Self {
            borrow_set,
            borrows_out_of_scope_at_location,
        }
    }

    /// Adds all borrows to the kill set, if those borrows are out of scope at `location`.
    /// That means they went out of a nonlexical scope.
    fn kill_loans_out_of_scope_at_location(&self, state: &mut BitSet, location: &MirLocation) {
        let Some(borrows) = self.borrows_out_of_scope_at_location.get(location) else {
            return;
        };
        for borrow in borrows {
            state.set_to(borrow.index, false);
        }
    }

    /// Kills any borrows that conflict with `place`.
    fn kill_borrows_on_place(&self, state: &mut BitSet, place: &MirPlace) {
        todo!()
    }
}

impl GenKillAnalysis for Borrows {
    fn direction(&self) -> Direction {
        Direction::Forward
    }

    /// bottom = nothing is reserved or activated yet
    fn bottom_value(&self, _body: &MirBodyImpl) -> BitSet {
        BitSet::new(self.borrow_set.size())
    }

    fn initialize_start_block(&self, _body: &MirBodyImpl, _state: &mut BitSet) {}

    fn apply_before_statement_effect(
        &self,
        state: &mut BitSet,
        _statement: &MirStatement,
        location: &MirLocation,
    ) {
        self.kill_loans_out_of_scope_at_location(state, location);
    }

    fn apply_statement_effect(
        &self,
        state: &mut BitSet,
        statement: &MirStatement,
        location: &MirLocation,
    ) {
        todo!()
    }

    fn apply_before_terminator_effect(
        &self,
        state: &mut BitSet,
        _terminator: &MirTerminator<MirBasicBlockImpl>,
        location: &MirLocation,
    ) {
        self.kill_loans_out_of_scope_at_location(state, location);
    }

    fn apply_terminator_effect(
        &self,
        _state: &mut BitSet,
        _terminator: &MirTerminator<MirBasicBlockImpl>,
        _location: &MirLocation,
    ) {
    }
}

pub trait BorrowsExt {
    fn ignore_borrow(&self, locals_state_at_exit: &LocalsStateAtExit) -> bool;
}

impl BorrowsExt for MirPlace {
    fn ignore_borrow(&self, locals_state_at_exit: &LocalsStateAtExit) -> bool {
        todo!()
    }
}
