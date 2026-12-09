//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/borrowck/MirBorrowCheckVisitor.kt

use crate::mir::schemas::impls::MirBodyImpl;
use rustc_hash::FxHashSet;

use crate::mir::borrowck::MirBorrowCheckResult;
use crate::mir::dataflow::framework::{BorrowData, BorrowSet, ResultsVisitor, State};
use crate::mir::dataflow::move_::{MoveData, MoveOut, MovePath};
use crate::mir::schemas::impls::MirBasicBlockImpl;
use crate::mir::schemas::{
    MirBorrowKind, MirLocation, MirOperand, MirPlace, MirRvalue, MirStatement, MirTerminator,
};
use crate::psi::element::AnyRsElement;

pub struct MirBorrowCheckVisitor<'a> {
    body: &'a MirBodyImpl,
    move_data: &'a MoveData,
    /// The set of borrows extracted from the MIR
    borrow_set: &'a BorrowSet,
    /// This keeps track of whether local variables are free-ed when the function exits even without a `StorageDead`,
    /// which appears to be the case for constants.
    locals_are_invalidated_at_exit: bool,
    uses_of_moved_value: FxHashSet<AnyRsElement>,
    uses_of_uninitialized_variable: FxHashSet<AnyRsElement>,
    move_out_while_borrowed_values: FxHashSet<AnyRsElement>,
}

impl<'a> MirBorrowCheckVisitor<'a> {
    pub fn new(
        body: &'a MirBodyImpl,
        move_data: &'a MoveData,
        borrow_set: &'a BorrowSet,
        locals_are_invalidated_at_exit: bool,
    ) -> MirBorrowCheckVisitor<'a> {
        MirBorrowCheckVisitor {
            body,
            move_data,
            borrow_set,
            locals_are_invalidated_at_exit,
            uses_of_moved_value: FxHashSet::default(),
            uses_of_uninitialized_variable: FxHashSet::default(),
            move_out_while_borrowed_values: FxHashSet::default(),
        }
    }

    pub fn result(&self) -> MirBorrowCheckResult {
        MirBorrowCheckResult {
            uses_of_uninitialized_variable: self
                .uses_of_uninitialized_variable
                .iter()
                .cloned()
                .collect(),
            uses_of_moved_value: self.uses_of_moved_value.iter().cloned().collect(),
            move_out_while_borrowed_values: self
                .move_out_while_borrowed_values
                .iter()
                .cloned()
                .collect(),
        }
    }

    fn mutate_place(&mut self, location: &MirLocation, place: &MirPlace, state: &State) {
        todo!()
    }

    fn consume_rvalue(&mut self, location: &MirLocation, rvalue: &MirRvalue, state: &State) {
        todo!()
    }

    fn consume_operand(&mut self, location: &MirLocation, operand: &MirOperand, state: &State) {
        todo!()
    }

    fn access_place(
        &mut self,
        location: &MirLocation,
        place: &MirPlace,
        read_or_write: &MirReadOrWrite<'_>,
        state: &State,
    ) {
        self.check_access_for_conflict(location, place, read_or_write, state)
    }

    fn check_access_for_conflict(
        &mut self,
        location: &MirLocation,
        place: &MirPlace,
        read_or_write: &MirReadOrWrite<'_>,
        state: &State,
    ) {
        todo!()
    }

    fn report_move_out_while_borrowed(&mut self, location: &MirLocation) {
        todo!()
    }

    fn check_activations(&mut self, location: &MirLocation, state: &State) {
        todo!()
    }

    fn check_if_full_path_is_moved(
        &mut self,
        location: &MirLocation,
        place: &MirPlace,
        state: &State,
    ) {
        todo!()
    }

    fn check_if_path_or_subpath_is_moved(
        &mut self,
        location: &MirLocation,
        place: &MirPlace,
        state: &State,
    ) {
        todo!()
    }

    fn move_path_closest_to(&self, place: &MirPlace) -> &'a MovePath {
        todo!()
    }

    /// If returns `None`, then there is no move path corresponding to a direct owner of `place`
    /// (which means there is nothing that borrowck tracks for its analysis).
    fn move_path_for_place(&self, place: &MirPlace) -> Option<&'a MovePath> {
        todo!()
    }

    fn report_use_of_moved_or_uninitialized(
        &mut self,
        location: &MirLocation,
        moved_place: &MirPlace,
        used_place: &MirPlace,
        move_path: &MovePath,
    ) {
        todo!()
    }

    fn get_moved_indexes(&self, location: &MirLocation, move_path: &MovePath) -> Vec<&'a MoveOut> {
        todo!()
    }
}

impl ResultsVisitor<State> for MirBorrowCheckVisitor<'_> {
    fn visit_statement_before_primary_effect(
        &mut self,
        state: &State,
        statement: &MirStatement,
        location: &MirLocation,
    ) {
        todo!()
    }

    fn visit_terminator_before_primary_effect(
        &mut self,
        state: &State,
        terminator: &MirTerminator<MirBasicBlockImpl>,
        location: &MirLocation,
    ) {
        todo!()
    }

    fn visit_terminator_after_primary_effect(
        &mut self,
        state: &State,
        terminator: &MirTerminator<MirBasicBlockImpl>,
        location: &MirLocation,
    ) {
        todo!()
    }
}

/// Kind of access to a value: read or write (For informational purposes only)
#[derive(Debug, Clone)]
pub enum MirReadOrWrite<'a> {
    /// From the RFC: "A *read* means that the existing data may be read, but will not be changed."
    Read(MirReadKind),
    /// From the RFC: "A *write* means that the data may be mutated to new values or otherwise invalidated (for
    /// example, it could be de-initialized, as in a move operation).
    Write(MirWriteKind),
    /// For two-phase borrows, we distinguish a reservation (which is treated like a Read) from an activation (which
    /// is treated like a write), and each of those is furthermore distinguished from Reads/Writes above.
    Reservation(MirWriteKind),
    Activation(MirWriteKind, &'a BorrowData),
}

/// Kind of read access to a value (For informational purposes only)
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MirReadKind {
    Borrow(MirBorrowKind),
    Copy,
}

/// Kind of write access to a value (For informational purposes only)
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MirWriteKind {
    StorageDeadOrDrop,
    MutableBorrow(MirBorrowKind),
    Mutate,
    Move,
}
