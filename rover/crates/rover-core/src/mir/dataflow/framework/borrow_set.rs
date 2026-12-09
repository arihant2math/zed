//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/dataflow/framework/BorrowSet.kt

use crate::mir::schemas::impls::MirBodyImpl;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use indexmap::{IndexMap, IndexSet};
use parking_lot::Mutex;
use rustc_hash::FxHashMap;

use crate::mir::WithIndex;
use crate::mir::dataflow::framework::BitSet;
use crate::mir::dataflow::move_::MoveData;
use crate::mir::schemas::{
    MirBody, MirBorrowKind, MirLocal, MirLocation, MirPlace, MirPlaceContext, MirRvalue, MirVisitor,
};
use crate::mir::util::{IndexAlloc, IndexKeyMap};

pub struct BorrowSet {
    /// The fundamental map relating bitvector indexes to the borrows in the MIR. Each borrow is also uniquely identified
    /// in the MIR by the [`MirLocation`] of the assignment statement in which it appears on the right hand side. Thus the
    /// location is the map key, and its position in the map corresponds to [`BorrowData`].
    pub location_map: IndexMap<MirLocation, Arc<BorrowData>>,

    /// Locations which activate borrows.
    /// NOTE: a given location may activate more than one borrow in the future when more general two-phase borrow support
    /// is introduced, but for now we only need to store one borrow index.
    activation_map: FxHashMap<MirLocation, Vec<Arc<BorrowData>>>,

    /// Map from local to all the borrows on that local.
    pub local_map: IndexKeyMap<MirLocal, IndexSet<Arc<BorrowData>>>,

    pub locals_state_at_exit: LocalsStateAtExit,

    borrow_data: IndexAlloc<BorrowData>,
}

impl BorrowSet {
    pub fn size(&self) -> usize {
        self.borrow_data.size()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Arc<BorrowData>> {
        self.location_map.values()
    }

    pub fn activations_at_location(&self, location: &MirLocation) -> &[Arc<BorrowData>] {
        self.activation_map
            .get(location)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    pub fn build(
        body: &MirBodyImpl,
        locals_are_invalidated_at_exit: bool,
        move_data: &MoveData,
    ) -> BorrowSet {
        todo!()
    }
}

impl<'a> IntoIterator for &'a BorrowSet {
    type Item = &'a Arc<BorrowData>;
    type IntoIter = indexmap::map::Values<'a, MirLocation, Arc<BorrowData>>;

    fn into_iter(self) -> Self::IntoIter {
        self.location_map.values()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TwoPhaseActivation {
    NotTwoPhase,
    NotActivated,
    ActivatedAt(MirLocation),
}

#[derive(Debug)]
pub struct BorrowData {
    pub index: usize,
    /// Location where the borrow reservation starts.
    /// In many cases, this will be equal to the activation location but not always.
    pub reserve_location: MirLocation,
    /// Location where the borrow is activated
    activation_location: Mutex<TwoPhaseActivation>,
    /// What kind of borrow this is
    pub kind: MirBorrowKind,
    /// Place from which we are borrowing
    pub borrowed_place: MirPlace,
    /// Place to which the borrow was stored
    pub assigned_place: MirPlace,
}

impl BorrowData {
    pub fn new(
        index: usize,
        reserve_location: MirLocation,
        activation_location: TwoPhaseActivation,
        kind: MirBorrowKind,
        borrowed_place: MirPlace,
        assigned_place: MirPlace,
    ) -> Self {
        Self {
            index,
            reserve_location,
            activation_location: Mutex::new(activation_location),
            kind,
            borrowed_place,
            assigned_place,
        }
    }

    pub fn activation_location(&self) -> TwoPhaseActivation {
        self.activation_location.lock().clone()
    }

    pub fn set_activation_location(&self, value: TwoPhaseActivation) {
        *self.activation_location.lock() = value;
    }
}

impl WithIndex for BorrowData {
    fn index(&self) -> usize {
        self.index
    }
}

impl PartialEq for BorrowData {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index
    }
}

impl Eq for BorrowData {}

impl Hash for BorrowData {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.index.hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalsStateAtExit {
    AllAreInvalidated,
    SomeAreInvalidated { has_storage_dead_or_moved: BitSet },
}

impl LocalsStateAtExit {
    pub fn build(
        locals_are_invalidated_at_exit: bool,
        body: &MirBodyImpl,
        move_data: &MoveData,
    ) -> LocalsStateAtExit {
        todo!()
    }
}

pub struct GatherBorrows<'a> {
    pub body: &'a MirBodyImpl,
    pub location_map: IndexMap<MirLocation, Arc<BorrowData>>,
    pub activation_map: FxHashMap<MirLocation, Vec<Arc<BorrowData>>>,
    pub local_map: IndexKeyMap<MirLocal, IndexSet<Arc<BorrowData>>>,

    /// When we encounter a 2-phase borrow statement, it will always be assigning into a temporary TEMP:
    ///
    /// TEMP = &foo
    ///
    /// We add TEMP into this map with `b`, where `b` is the index of the borrow. When we find a later use of this
    /// activation, we remove from the map (and add to the "tombstone" set below).
    pending_activations: IndexKeyMap<MirLocal, Arc<BorrowData>>,

    pub locals_state_at_exit: LocalsStateAtExit,
    pub borrow_data: IndexAlloc<BorrowData>,
}

impl<'a> GatherBorrows<'a> {
    pub fn new(
        body: &'a MirBodyImpl,
        location_map: IndexMap<MirLocation, Arc<BorrowData>>,
        activation_map: FxHashMap<MirLocation, Vec<Arc<BorrowData>>>,
        local_map: IndexKeyMap<MirLocal, IndexSet<Arc<BorrowData>>>,
        pending_activations: IndexKeyMap<MirLocal, Arc<BorrowData>>,
        locals_state_at_exit: LocalsStateAtExit,
        borrow_data: IndexAlloc<BorrowData>,
    ) -> Self {
        Self {
            body,
            location_map,
            activation_map,
            local_map,
            pending_activations,
            locals_state_at_exit,
            borrow_data,
        }
    }

    fn insert_as_pending_if_two_phase(
        &mut self,
        assigned_place: &MirPlace,
        kind: &MirBorrowKind,
        borrow_data: &Arc<BorrowData>,
    ) {
        todo!()
    }
}

impl MirVisitor for GatherBorrows<'_> {
    fn return_place(&self) -> MirLocal {
        self.body.return_place().clone()
    }

    fn visit_assign(&mut self, place: &MirPlace, rvalue: &MirRvalue, location: &MirLocation) {
        todo!()
    }

    fn visit_local(&mut self, local: &MirLocal, context: &MirPlaceContext, location: &MirLocation) {
        todo!()
    }
}
