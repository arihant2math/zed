//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/dataflow/impls/Borrows.kt

use crate::mir::schemas::impls::MirBodyImpl;
use std::sync::Arc;

use rustc_hash::FxHashMap;

use crate::mir::dataflow::framework::{
    BitSet, BorrowData, BorrowSet, Direction, GenKillAnalysis, LocalsStateAtExit,
};
use crate::mir::schemas::impls::MirBasicBlockImpl;
use crate::mir::schemas::{
    MirLocation, MirPlace, MirProjectionElem, MirRvalue, MirStatement, MirStatementKind,
    MirTerminator,
};
use crate::types::ty::TyKind;

pub struct Borrows {
    borrow_set: Arc<BorrowSet>,
    borrows_out_of_scope_at_location: FxHashMap<MirLocation, Vec<Arc<BorrowData>>>,
}

impl Borrows {
    pub fn new(
        borrow_set: Arc<BorrowSet>,
        borrows_out_of_scope_at_location: FxHashMap<MirLocation, Vec<Arc<BorrowData>>>,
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
        let Some(other_borrows_of_local) = self.borrow_set.local_map.get(&place.local) else {
            return;
        };

        // If the borrowed place is a local with no projections, all other borrows of this local must conflict.
        // This is purely an optimization, so we don't have to call `places_conflict` for every borrow.
        if place.projections.is_empty() {
            if !place.local.is_ref_to_static() {
                for borrow in other_borrows_of_local {
                    state.set_to(borrow.index, false);
                }
            }
        }
        // Projected places can only be checked for conflicts with `places_conflict`, which is not supported yet,
        // so no borrow is known to definitely conflict with them.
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
        match &statement.kind {
            MirStatementKind::Assign { place, rvalue } => {
                if let MirRvalue::Ref {
                    place: borrowed, ..
                } = rvalue
                {
                    if borrowed.ignore_borrow(&self.borrow_set.locals_state_at_exit) {
                        return;
                    }
                    let Some(borrow_data) = self.borrow_set.location_map.get(location) else {
                        return;
                    };
                    state.set(borrow_data.index);
                }

                // Make sure there are no remaining borrows for variables that are assigned over.
                self.kill_borrows_on_place(state, place);
            }
            MirStatementKind::StorageDead { local } => {
                // Make sure there are no remaining borrows for locals that are gone out of scope.
                self.kill_borrows_on_place(state, &MirPlace::new(local.clone(), Vec::new()));
            }
            _ => {}
        }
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
        // If a local variable is immutable, then we only need to track borrows to guard against two kinds of errors:
        // * The variable being dropped while still borrowed (e.g., because the fn returns a reference to a local variable)
        // * The variable being moved while still borrowed
        //
        // In particular, the variable cannot be mutated -- the "access checks" will fail -- so we don't have to worry
        // about mutation while borrowed.
        if let LocalsStateAtExit::SomeAreInvalidated {
            has_storage_dead_or_moved,
        } = locals_state_at_exit
        {
            if !has_storage_dead_or_moved.get(self.local.index) && !self.local.mutability.is_mut() {
                return true;
            }
        }

        if let Some(MirProjectionElem::Deref) = self.projections.first() {
            match self.local.ty.kind() {
                // Borrows through a shared reference are tracked here, including those of thread-local statics.
                TyKind::Reference(it) if !it.mutability.is_mut() => return false,
                // For both derefs of raw pointers and `&T` references, the original path is `Copy` and therefore
                // not significant. In particular, there is nothing the user can do to the original path that would
                // invalidate the newly created reference -- and if there were, then the user could have copied the
                // original path into a new variable and borrowed *that* one, leaving the original path unborrowed.
                TyKind::Pointer(_) => return true,
                _ => {}
            }
        }

        false
    }
}
