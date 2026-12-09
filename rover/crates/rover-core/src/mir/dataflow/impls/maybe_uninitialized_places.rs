//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/dataflow/impls/MaybeUninitializedPlaces.kt

use std::sync::Arc;

use rover_base::stdext::BitSet;

use crate::mir::dataflow::framework::{Analysis, Direction, GenKillAnalysis};
use crate::mir::dataflow::move_::{
    drop_flag_effects_for_function_entry, drop_flag_effects_for_location, on_all_children_bits,
    DropFlagState, LookupResult, MoveData, MovePath,
};
use crate::mir::schemas::{MirBasicBlock, MirBody, MirLocation, MirPlace, MirStatement, MirTerminator};

pub struct MaybeUninitializedPlaces {
    move_data: Arc<MoveData>,
}

impl MaybeUninitializedPlaces {
    pub fn new(move_data: Arc<MoveData>) -> Self {
        Self { move_data }
    }

    fn update_bits(state: &mut BitSet, move_path: &MovePath, move_path_state: DropFlagState) {
        state.set(move_path.index, move_path_state == DropFlagState::Absent);
    }
}

impl Analysis<BitSet> for MaybeUninitializedPlaces {
    fn direction(&self) -> Direction {
        Direction::Forward
    }

    /// bottom = all initialized
    fn bottom_value(&self, _body: &MirBody) -> BitSet {
        BitSet::new(self.move_data.move_paths_count)
    }

    /// Sets all bits to 1 (uninit) before gathering counter-evidence.
    fn initialize_start_block(&self, body: &MirBody, state: &mut BitSet) {
        state.set_range(0, self.move_data.move_paths_count);
        drop_flag_effects_for_function_entry(body, &self.move_data, |path, drop_flag_state| {
            debug_assert!(drop_flag_state == DropFlagState::Present);
            state.clear(path.index);
        });
    }

    fn join(&self, state1: &mut BitSet, state2: &BitSet) -> bool {
        let old = state1.clone();
        state1.or(state2);
        *state1 != old
    }

    fn copy_state(&self, state: &BitSet) -> BitSet {
        state.clone()
    }

    fn apply_statement_effect(&self, state: &mut BitSet, _statement: &MirStatement, location: &MirLocation) {
        drop_flag_effects_for_location(&self.move_data, location, |move_path, move_path_state| {
            Self::update_bits(state, move_path, move_path_state);
        });
    }

    fn apply_terminator_effect(
        &self,
        state: &mut BitSet,
        _terminator: &MirTerminator<MirBasicBlock>,
        location: &MirLocation,
    ) {
        drop_flag_effects_for_location(&self.move_data, location, |move_path, move_path_state| {
            Self::update_bits(state, move_path, move_path_state);
        });
    }

    fn apply_call_return_effect(&self, state: &mut BitSet, _block: &MirBasicBlock, return_place: &MirPlace) {
        if let LookupResult::Exact { move_path } = self.move_data.rev_lookup.find(return_place) {
            on_all_children_bits(&move_path, |it| {
                Self::update_bits(state, it, DropFlagState::Present);
            });
        }
    }
}

impl GenKillAnalysis for MaybeUninitializedPlaces {}
