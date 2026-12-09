//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/dataflow/move/DropFlagEffect.kt

use rover_db::RoverDb;

use crate::dfa::borrowck::gather_loans::gather_moves::GatherMovesRsStructOrEnumItemElementExt;
use crate::mir::schemas::impls::MirBodyImpl;
use crate::mir::dataflow::move_::move_paths::{InitKind, LookupResult, MoveData, MovePath};
use crate::mir::schemas::{MirBody, MirLocation, MirPlace};
use crate::psi::ext::{AnyRsStructOrEnumItemElement, RsStructItemExt, RsStructKind};
use crate::types::ty::TyKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DropFlagState {
    /// The tracked value is initialized and needs to be dropped when leaving its scope.
    Present,
    /// The tracked value is uninitialized or was moved out of and does not need to be dropped
    /// when leaving its scope.
    Absent,
}

pub fn drop_flag_effects_for_location(
    db: &RoverDb,
    move_data: &MoveData,
    loc: &MirLocation,
    mut callback: impl FnMut(&MovePath, DropFlagState),
) {
    for mi in move_data.loc_map.get(loc).into_iter().flatten() {
        on_all_children_bits(db, &mi.path, |mpi| callback(mpi, DropFlagState::Absent));
    }

    for_location_inits(db, move_data, loc, |it| {
        callback(it, DropFlagState::Present)
    });
}

pub fn for_location_inits(
    db: &RoverDb,
    move_data: &MoveData,
    loc: &MirLocation,
    mut callback: impl FnMut(&MovePath),
) {
    for init in move_data.init_loc_map.get(loc).into_iter().flatten() {
        match init.kind {
            InitKind::Deep => on_all_children_bits(db, &init.path, &mut callback),
            InitKind::Shallow => callback(&init.path),
            InitKind::NonPanicPathOnly => {}
        }
    }
}

pub fn on_all_children_bits(
    db: &RoverDb,
    move_path: &MovePath,
    mut each_child: impl FnMut(&MovePath),
) {
    on_all_children_bits_dyn(db, move_path, &mut each_child);
}

fn on_all_children_bits_dyn(
    db: &RoverDb,
    move_path: &MovePath,
    each_child: &mut dyn FnMut(&MovePath),
) {
    each_child(move_path);

    if is_terminal_path(db, move_path) {
        return;
    }

    let mut next_child = move_path.first_child();
    while let Some(child) = next_child {
        on_all_children_bits_dyn(db, &child, each_child);
        next_child = child.next_sibling();
    }
}

pub fn drop_flag_effects_for_function_entry(
    db: &RoverDb,
    body: &MirBodyImpl,
    move_data: &MoveData,
    mut callback: impl FnMut(&MovePath, DropFlagState),
) {
    for arg in body.args() {
        let lookup_result = move_data
            .rev_lookup
            .find_mir_place(&MirPlace::new(arg.clone(), Vec::new()));
        on_lookup_result_bits(db, &lookup_result, |it| {
            callback(it, DropFlagState::Present)
        });
    }
}

fn on_lookup_result_bits(
    db: &RoverDb,
    lookup_result: &LookupResult,
    each_child: impl FnMut(&MovePath),
) {
    match lookup_result {
        LookupResult::Exact { move_path } => on_all_children_bits(db, move_path, each_child),
        // access to untracked value - do not touch children
        LookupResult::Parent { .. } => {}
    }
}

fn is_terminal_path(db: &RoverDb, move_path: &MovePath) -> bool {
    let ty = move_path.place().ty(db).ty;
    match ty.kind() {
        TyKind::Adt(adt) => {
            let is_union = matches!(
                &adt.item,
                AnyRsStructOrEnumItemElement::StructItem(it)
                    if it.struct_kind(db) == RsStructKind::Union
            );
            (adt.item.has_destructor(db) && !ty.is_box(db)) || is_union
        }
        TyKind::Slice(_) | TyKind::Reference(_) | TyKind::Pointer(_) => true,
        _ => false,
    }
}
