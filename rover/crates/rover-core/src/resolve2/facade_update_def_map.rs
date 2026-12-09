//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/FacadeUpdateDefMap.kt

use std::sync::Arc;

use rover_db::RoverDb;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::crate_::{CratePersistentId, CrateRef};
use crate::resolve2::crate_def_map::CrateDefMap;
use crate::resolve2::def_map_service::{DefMapHolder, DefMapService};

impl DefMapService {
    /// Returns the def map stored in the [`DefMapHolder`] if it is up-to-date. Otherwise
    /// rebuilds (if needed) the [`CrateDefMap`] of `crate_` and of all its dependencies. If the
    /// process is cancelled, only some def maps could be updated; the others will be updated by
    /// the next call.
    pub fn get_or_update_if_needed(
        &self,
        db: &RoverDb,
        crate_: CratePersistentId,
    ) -> Option<Arc<CrateDefMap>> {
        self.get_or_update_if_needed_list(db, &[crate_])
            .remove(&crate_)
            .flatten()
    }

    pub fn get_or_update_if_needed_list(
        &self,
        db: &RoverDb,
        crates: &[CratePersistentId],
    ) -> FxHashMap<CratePersistentId, Option<Arc<CrateDefMap>>> {
        todo!()
    }

    /// Called from the macro expansion task.
    pub fn update_def_map_for_all_crates_with_write_action_priority(
        &self,
        db: &RoverDb,
        multithread: bool,
    ) -> Vec<Arc<CrateDefMap>> {
        todo!()
    }

    pub fn update_def_map_for_all_crates(
        &self,
        db: &RoverDb,
        multithread: bool,
    ) -> Vec<Arc<CrateDefMap>> {
        todo!()
    }

    fn do_update_def_map_for_all_crates(
        &self,
        db: &RoverDb,
        multithread: bool,
        root_crate_ids: Option<&[CratePersistentId]>,
    ) -> Vec<Arc<CrateDefMap>> {
        todo!()
    }
}

pub fn force_rebuild_def_map_for_all_crates(db: &RoverDb, multithread: bool) {
    todo!()
}

pub fn force_rebuild_def_map_for_crate(db: &RoverDb, crate_id: CratePersistentId) {
    todo!()
}

pub fn get_all_def_maps(db: &RoverDb) -> Vec<Arc<CrateDefMap>> {
    todo!()
}

struct DefMapUpdater<'a> {
    db: &'a RoverDb,
    def_map_service: &'a DefMapService,
    /// Can use only the current thread inside a write transaction.
    multithread: bool,
    pool: &'static rayon::ThreadPool,
    top_sorted_crates: Arc<[CrateRef]>,
    /// Crates to check for update: all crates if `root_crate_ids` is `None`, otherwise the root
    /// crates and all their dependencies.
    crates: Vec<CrateRef>,
    number_updated_crates: usize,
}

impl<'a> DefMapUpdater<'a> {
    fn new(
        db: &'a RoverDb,
        root_crate_ids: Option<&[CratePersistentId]>,
        def_map_service: &'a DefMapService,
        multithread: bool,
    ) -> DefMapUpdater<'a> {
        todo!()
    }

    fn run(&mut self) -> Vec<Arc<CrateDefMap>> {
        todo!()
    }

    fn do_run(&mut self) {
        todo!()
    }

    fn find_crates_to_check(&self) -> Vec<(CrateRef, Arc<DefMapHolder>)> {
        todo!()
    }

    fn find_crates_to_update(
        &self,
        crates_to_check: Vec<(CrateRef, Arc<DefMapHolder>)>,
    ) -> Vec<CrateRef> {
        todo!()
    }

    fn get_crates_to_update_with_reversed_dependencies(
        &self,
        crates_to_update: &[CrateRef],
    ) -> FxHashSet<CrateRef> {
        todo!()
    }

    fn get_built_def_maps(
        &self,
        crates_to_update_all: &FxHashSet<CrateRef>,
    ) -> FxHashMap<CrateRef, Arc<CrateDefMap>> {
        todo!()
    }
}

fn with_reversed_dependencies(crates: &[CrateRef]) -> FxHashSet<CrateRef> {
    todo!()
}

fn top_sort(crates: &FxHashSet<CrateRef>, top_sorted_crates: &[CrateRef]) -> Vec<CrateRef> {
    todo!()
}

/// Does not preserve the order of elements.
fn filter_async<T: Send>(
    pool: &rayon::ThreadPool,
    elements: Vec<T>,
    predicate: impl Fn(&T) -> bool + Sync,
) -> Vec<T> {
    todo!()
}
