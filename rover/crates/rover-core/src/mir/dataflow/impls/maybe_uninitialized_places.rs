//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/dataflow/impls/MaybeUninitializedPlaces.kt

use std::sync::Arc;

use rover_db::RoverDb;

use crate::mir::dataflow::framework::{BitSet, Direction, GenKillAnalysis};
use crate::mir::dataflow::move_::{
    DropFlagState, LookupResult, MoveData, MovePath, drop_flag_effects_for_function_entry,
    drop_flag_effects_for_location, on_all_children_bits,
};
use crate::mir::schemas::impls::{MirBasicBlockImpl, MirBodyImpl};
use crate::mir::schemas::{MirLocation, MirPlace, MirStatement, MirTerminator};

pub struct MaybeUninitializedPlaces<'db> {
    db: &'db RoverDb,
    move_data: Arc<MoveData>,
}

impl<'db> MaybeUninitializedPlaces<'db> {
    pub fn new(db: &'db RoverDb, move_data: Arc<MoveData>) -> Self {
        Self { db, move_data }
    }

    fn update_bits(state: &mut BitSet, move_path: &MovePath, move_path_state: DropFlagState) {
        state.set_to(move_path.index(), move_path_state == DropFlagState::Absent);
    }
}

impl GenKillAnalysis for MaybeUninitializedPlaces<'_> {
    fn direction(&self) -> Direction {
        Direction::Forward
    }

    /// bottom = all initialized
    fn bottom_value(&self, _body: &MirBodyImpl) -> BitSet {
        BitSet::new(self.move_data.move_paths_count())
    }

    /// Sets all bits to 1 (uninit) before gathering counter-evidence.
    fn initialize_start_block(&self, body: &MirBodyImpl, state: &mut BitSet) {
        state.set_range(0, self.move_data.move_paths_count());
        drop_flag_effects_for_function_entry(
            self.db,
            body,
            &self.move_data,
            |path, drop_flag_state| {
                debug_assert!(drop_flag_state == DropFlagState::Present);
                state.clear(path.index());
            },
        );
    }

    fn apply_statement_effect(
        &self,
        state: &mut BitSet,
        _statement: &MirStatement,
        location: &MirLocation,
    ) {
        drop_flag_effects_for_location(
            self.db,
            &self.move_data,
            location,
            |move_path, move_path_state| {
                Self::update_bits(state, move_path, move_path_state);
            },
        );
    }

    fn apply_terminator_effect(
        &self,
        state: &mut BitSet,
        _terminator: &MirTerminator<MirBasicBlockImpl>,
        location: &MirLocation,
    ) {
        drop_flag_effects_for_location(
            self.db,
            &self.move_data,
            location,
            |move_path, move_path_state| {
                Self::update_bits(state, move_path, move_path_state);
            },
        );
    }

    fn apply_call_return_effect(
        &self,
        state: &mut BitSet,
        _block: &MirBasicBlockImpl,
        return_place: &MirPlace,
    ) {
        if let LookupResult::Exact { move_path } =
            self.move_data.rev_lookup.find_mir_place(return_place)
        {
            on_all_children_bits(self.db, &move_path, |it| {
                Self::update_bits(state, it, DropFlagState::Present);
            });
        }
    }
}
