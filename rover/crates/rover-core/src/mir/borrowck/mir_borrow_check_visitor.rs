//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/borrowck/MirBorrowCheckVisitor.kt

use rustc_hash::FxHashSet;

use crate::mir::borrowck::MirBorrowCheckResult;
use crate::mir::dataflow::framework::{BorrowData, BorrowSet, ResultsVisitor, State};
use crate::mir::dataflow::move_::{InitKind, LookupResult, MoveData, MoveOut, MovePath};
use crate::mir::schemas::impls::{MirBasicBlockImpl, MirBodyImpl};
use crate::mir::schemas::{
    MirBasicBlock, MirBody, MirBorrowKind, MirLocation, MirOperand, MirPlace, MirProjectionElem,
    MirRvalue, MirStatement, MirStatementKind, MirTerminator,
};
use crate::psi::element::{AnyRsElement, FromPsiNode};

pub struct MirBorrowCheckVisitor<'a> {
    body: &'a MirBodyImpl,
    move_data: &'a MoveData,
    /// The set of borrows extracted from the MIR
    borrow_set: &'a BorrowSet,
    /// This keeps track of whether local variables are free-ed when the function exits even without a `StorageDead`,
    /// which appears to be the case for constants.
    #[allow(dead_code)]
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
        self.access_place(
            location,
            place,
            &MirReadOrWrite::Write(MirWriteKind::Mutate),
            state,
        );
    }

    fn consume_rvalue(&mut self, location: &MirLocation, rvalue: &MirRvalue, state: &State) {
        match rvalue {
            MirRvalue::Ref { borrow_kind, place } => {
                let read_or_write = match *borrow_kind {
                    MirBorrowKind::Shallow | MirBorrowKind::Shared => {
                        MirReadOrWrite::Read(MirReadKind::Borrow(*borrow_kind))
                    }
                    MirBorrowKind::Unique | MirBorrowKind::Mut { .. } => {
                        let write_kind = MirWriteKind::MutableBorrow(*borrow_kind);
                        if borrow_kind.allow_two_phase_borrow() {
                            MirReadOrWrite::Reservation(write_kind)
                        } else {
                            MirReadOrWrite::Write(write_kind)
                        }
                    }
                };

                self.access_place(location, place, &read_or_write, state);
                self.check_if_path_or_subpath_is_moved(location, place, state);
            }

            MirRvalue::AddressOf | MirRvalue::CopyForDeref => {
                unreachable!("unsupported rvalue in borrowck: {rvalue:?}")
            }

            MirRvalue::ThreadLocalRef | MirRvalue::NullaryOpUse => {}

            MirRvalue::Use(operand)
            | MirRvalue::UnaryOpUse { operand, .. }
            | MirRvalue::Repeat { operand, .. }
            | MirRvalue::Cast { operand, .. } => self.consume_operand(location, operand, state),

            MirRvalue::BinaryOpUse { left, right, .. }
            | MirRvalue::CheckedBinaryOpUse { left, right, .. } => {
                self.consume_operand(location, left, state);
                self.consume_operand(location, right, state);
            }

            MirRvalue::Aggregate { operands, .. } => {
                for operand in operands {
                    self.consume_operand(location, operand, state);
                }
            }

            MirRvalue::Len(place) | MirRvalue::Discriminant(place) => {
                self.access_place(
                    location,
                    place,
                    &MirReadOrWrite::Read(MirReadKind::Copy),
                    state,
                );
                self.check_if_path_or_subpath_is_moved(location, place, state);
            }
        }
    }

    fn consume_operand(&mut self, location: &MirLocation, operand: &MirOperand, state: &State) {
        match operand {
            MirOperand::Constant(_) => {}
            MirOperand::Copy(place) => {
                self.access_place(
                    location,
                    place,
                    &MirReadOrWrite::Read(MirReadKind::Copy),
                    state,
                );
                self.check_if_path_or_subpath_is_moved(location, place, state);
            }
            MirOperand::Move(place) => {
                self.access_place(
                    location,
                    place,
                    &MirReadOrWrite::Write(MirWriteKind::Move),
                    state,
                );
                self.check_if_path_or_subpath_is_moved(location, place, state);
            }
        }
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
        let borrow_set = self.borrow_set;
        for borrow in borrow_set {
            if !state.borrows.get(borrow.index) || !places_conflict(&borrow.borrowed_place, place) {
                continue;
            }

            let is_shared_or_shallow =
                matches!(borrow.kind, MirBorrowKind::Shared | MirBorrowKind::Shallow);
            let is_mutable = matches!(
                borrow.kind,
                MirBorrowKind::Unique | MirBorrowKind::Mut { .. }
            );

            match read_or_write {
                // Obviously an activation is compatible with its own reservation (or even prior activating uses of
                // same borrow); so don't check if they interfere.
                //
                // NOTE: *reservations* do conflict with themselves; thus aren't injecting unsoundness w/ this check.
                MirReadOrWrite::Activation(_, activated) if **activated == **borrow => {}

                MirReadOrWrite::Read(_) if is_shared_or_shallow => {}
                MirReadOrWrite::Read(MirReadKind::Borrow(MirBorrowKind::Shallow)) if is_mutable => {
                }

                // This used to be a future compatibility warning (to be disallowed on NLL).
                // See rust-lang/rust#56254
                MirReadOrWrite::Reservation(_) if is_shared_or_shallow => {}

                // Handled by initialization checks.
                MirReadOrWrite::Write(MirWriteKind::Move)
                    if borrow.kind == MirBorrowKind::Shallow => {}

                MirReadOrWrite::Read(_) if is_mutable => {}

                MirReadOrWrite::Activation(kind, _)
                | MirReadOrWrite::Reservation(kind)
                | MirReadOrWrite::Write(kind) => {
                    if *kind == MirWriteKind::Move {
                        self.report_move_out_while_borrowed(location);
                    }
                }

                MirReadOrWrite::Read(_) => {}
            }
        }
    }

    fn element_at(location: &MirLocation) -> Option<AnyRsElement> {
        let reference = location.source().span.reference()?.node()?.clone();
        AnyRsElement::from_psi_node(reference)
    }

    fn report_move_out_while_borrowed(&mut self, location: &MirLocation) {
        if let Some(element) = Self::element_at(location) {
            self.move_out_while_borrowed_values.insert(element);
        }
    }

    fn check_activations(&mut self, location: &MirLocation, state: &State) {
        // Two-phase borrow support: For each activation that is newly generated at this statement, check if it
        // interferes with another borrow.
        let borrow_set = self.borrow_set;
        for borrow in borrow_set.activations_at_location(location) {
            assert!(
                matches!(
                    borrow.kind,
                    MirBorrowKind::Unique | MirBorrowKind::Mut { .. }
                ),
                "only mutable borrows should be 2-phase"
            );

            let read_or_write =
                MirReadOrWrite::Activation(MirWriteKind::MutableBorrow(borrow.kind), borrow);
            self.access_place(location, &borrow.borrowed_place, &read_or_write, state);

            // We do not need to call `check_if_path_or_subpath_is_moved` again, as we already called it when we made
            // the initial reservation.
        }
    }

    fn check_if_full_path_is_moved(
        &mut self,
        location: &MirLocation,
        place: &MirPlace,
        state: &State,
    ) {
        let move_path = self.move_path_closest_to(place);
        if state.uninits.get(move_path.index()) {
            self.report_use_of_moved_or_uninitialized(location, &move_path);
        }
    }

    fn check_if_path_or_subpath_is_moved(
        &mut self,
        location: &MirLocation,
        place: &MirPlace,
        state: &State,
    ) {
        self.check_if_full_path_is_moved(location, place, state);

        let Some(move_path) = self.move_path_for_place(place) else {
            return;
        };
        let Some(uninit_move_path) =
            move_path.find_in_move_path_or_its_descendants(|it| state.uninits.get(it.index()))
        else {
            return;
        };
        self.report_use_of_moved_or_uninitialized(location, &uninit_move_path);
    }

    fn move_path_closest_to(&self, place: &MirPlace) -> MovePath {
        match self.move_data.rev_lookup.find_mir_place(place) {
            LookupResult::Exact { move_path } => move_path,
            LookupResult::Parent { move_path } => {
                move_path.expect("invariant: every local has a move path")
            }
        }
    }

    /// If returns `None`, then there is no move path corresponding to a direct owner of `place`
    /// (which means there is nothing that borrowck tracks for its analysis).
    fn move_path_for_place(&self, place: &MirPlace) -> Option<MovePath> {
        match self.move_data.rev_lookup.find_mir_place(place) {
            LookupResult::Exact { move_path } => Some(move_path),
            LookupResult::Parent { .. } => None,
        }
    }

    fn report_use_of_moved_or_uninitialized(
        &mut self,
        location: &MirLocation,
        move_path: &MovePath,
    ) {
        let move_out_indices = self.get_moved_indexes(location, move_path);
        if let Some(element) = Self::element_at(location) {
            if move_out_indices.is_empty() {
                self.uses_of_uninitialized_variable.insert(element);
            } else {
                self.uses_of_moved_value.insert(element);
            }
        }
    }

    #[allow(clippy::mutable_key_type)]
    fn get_moved_indexes(&self, location: &MirLocation, move_path: &MovePath) -> Vec<&'a MoveOut> {
        let predecessors = self.body.get_basic_blocks_predecessors();
        let predecessor_locations = |location: &MirLocation| -> Vec<MirLocation> {
            if location.statement_index == 0 {
                predecessors
                    .get(&location.block)
                    .iter()
                    .map(|it| it.terminator_location())
                    .collect()
            } else {
                vec![MirLocation::new(
                    location.block.clone(),
                    location.statement_index - 1,
                )]
            }
        };

        let move_paths: Vec<MovePath> = move_path.ancestors().collect();

        let mut stack = Vec::new();
        let mut back_edge_stack = Vec::new();
        for predecessor in predecessor_locations(location) {
            // TODO `location.dominates(predecessor)`
            let dominates = false;
            if dominates {
                back_edge_stack.push(predecessor);
            } else {
                stack.push(predecessor);
            }
        }

        let mut reached_start = false;

        // Check if the move path is initialized as an argument
        let is_argument = self
            .body
            .args()
            .iter()
            .any(|local| move_paths.contains(&self.move_data.rev_lookup.find_mir_local(local)));

        let mut visited = FxHashSet::default();
        let mut result: Vec<&'a MoveOut> = Vec::new();
        let move_data = self.move_data;
        let dfs_iter = |location: &MirLocation,
                        visited: &mut FxHashSet<MirLocation>,
                        result: &mut Vec<&'a MoveOut>|
         -> bool {
            if !visited.insert(location.clone()) {
                return true;
            }

            // Check for moves.
            // This analysis only tries to find moves explicitly written by the user,
            // so we ignore the move-outs created by `StorageDead` and at the beginning of a function.
            let is_storage_dead = matches!(
                location.statement(),
                Some(MirStatement {
                    kind: MirStatementKind::StorageDead { .. },
                    ..
                })
            );
            if !is_storage_dead {
                for move_out in move_data.loc_map.get(location).into_iter().flatten() {
                    if move_paths.contains(&move_out.path) {
                        result.push(move_out);
                        return true;
                    }
                }
            }

            // Check for inits
            let mut any_match = false;
            for init in move_data.init_loc_map.get(location).into_iter().flatten() {
                match init.kind {
                    InitKind::Deep | InitKind::NonPanicPathOnly => {
                        if move_paths.contains(&init.path) {
                            any_match = true;
                        }
                    }
                    InitKind::Shallow => {
                        if *move_path == init.path {
                            any_match = true;
                        }
                    }
                }
            }
            any_match
        };

        while let Some(location) = stack.pop() {
            if dfs_iter(&location, &mut visited, &mut result) {
                continue;
            }

            let mut has_predecessor = false;
            for predecessor in predecessor_locations(&location) {
                // TODO `location.dominates(predecessor)`
                let dominates = false;
                if dominates {
                    back_edge_stack.push(predecessor);
                } else {
                    stack.push(predecessor);
                }
                has_predecessor = true;
            }

            if !has_predecessor {
                reached_start = true;
            }
        }

        // Process back edges (moves in future loop iterations) only if
        // the move path is definitely initialized upon loop entry
        if (is_argument || !reached_start) && result.is_empty() {
            while let Some(location) = back_edge_stack.pop() {
                if dfs_iter(&location, &mut visited, &mut result) {
                    continue;
                }

                for _ in predecessor_locations(&location) {
                    back_edge_stack.push(location.clone());
                }
            }
        }

        result
    }
}

impl ResultsVisitor<State> for MirBorrowCheckVisitor<'_> {
    fn visit_statement_before_primary_effect(
        &mut self,
        state: &State,
        statement: &MirStatement,
        location: &MirLocation,
    ) {
        self.check_activations(location, state);

        match &statement.kind {
            MirStatementKind::Assign { place, rvalue } => {
                self.consume_rvalue(location, rvalue, state);
                self.mutate_place(location, place, state);
            }
            MirStatementKind::FakeRead { place, .. } => {
                self.check_if_path_or_subpath_is_moved(location, place, state);
            }
            MirStatementKind::StorageDead { .. } | MirStatementKind::StorageLive { .. } => {}
        }
    }

    fn visit_terminator_before_primary_effect(
        &mut self,
        state: &State,
        _terminator: &MirTerminator<MirBasicBlockImpl>,
        location: &MirLocation,
    ) {
        self.check_activations(location, state);
    }
}

/// Whether an access to `access` may overlap with the borrowed place `borrowed`: their locals
/// are the same and their projections don't diverge into disjoint fields, variants or constant
/// indices.
fn places_conflict(borrowed: &MirPlace, access: &MirPlace) -> bool {
    if borrowed.local.index != access.local.index {
        return false;
    }
    let disjoint = borrowed
        .projections
        .iter()
        .zip(&access.projections)
        .any(|pair| match pair {
            (
                MirProjectionElem::Field { field_index: a, .. },
                MirProjectionElem::Field { field_index: b, .. },
            ) => a != b,
            (
                MirProjectionElem::Downcast {
                    variant_index: a, ..
                },
                MirProjectionElem::Downcast {
                    variant_index: b, ..
                },
            ) => a != b,
            (
                MirProjectionElem::ConstantIndex {
                    offset: a,
                    from_end: a_from_end,
                    ..
                },
                MirProjectionElem::ConstantIndex {
                    offset: b,
                    from_end: b_from_end,
                    ..
                },
            ) => a_from_end == b_from_end && a != b,
            _ => false,
        });
    !disjoint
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
