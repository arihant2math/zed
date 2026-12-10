//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/FacadeUpdateDefMap.kt

use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::MutexGuard;
use rayon::prelude::*;
use rover_base::cancel::{
    check_canceled_current, current_cancellation_token, with_cancellation_token,
};
use rover_base::experiments::FeatureOverrides;
use rover_db::RoverDb;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::crate_::{CrateGraphServiceExt, CratePersistentId, CrateRef};
use crate::resolve2::crate_def_map::{CrateDefMap, RESOLVE_LOG};
use crate::resolve2::def_map_service::{DefMapHolder, DefMapService, DefMapServiceExt};
use crate::resolve2::def_maps_builder::DefMapsBuilder;
use crate::resolve2::resolve_common_thread_pool::ResolveCommonThreadPool;

const LOCK_POLL_INTERVAL: Duration = Duration::from_millis(10);

thread_local! {
    static HOLDS_DEF_MAPS_BUILD_LOCK: Cell<bool> = const { Cell::new(false) };
}

/// Holds [`DefMapService::def_maps_build_lock`]; the lock is not reentrant.
struct DefMapsBuildLockGuard<'a> {
    _guard: MutexGuard<'a, ()>,
}

impl Drop for DefMapsBuildLockGuard<'_> {
    fn drop(&mut self) {
        HOLDS_DEF_MAPS_BUILD_LOCK.with(|holds| holds.set(false));
    }
}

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
        let holders: Vec<Arc<DefMapHolder>> = crates
            .iter()
            .map(|&crate_| self.get_def_map_holder(crate_))
            .collect();

        if holders.iter().all(|holder| holder.has_latest_stamp(db)) {
            return def_maps_of(&holders);
        }
        if db.is_dumb_mode() {
            tracing::debug!(
                target: RESOLVE_LOG,
                "Can't update DefMaps in dumb mode; returning the existing ones"
            );
            return def_maps_of(&holders);
        }

        let Some(_lock) = self.lock_def_maps_build() else {
            return def_maps_of(&holders);
        };
        if holders.iter().all(|holder| holder.has_latest_stamp(db)) {
            return def_maps_of(&holders);
        }

        DefMapUpdater::new(db, Some(crates), self, true).run();
        for holder in &holders {
            if self.has_def_map_for(holder.crate_id) {
                holder.check_has_latest_stamp(db);
            }
        }
        def_maps_of(&holders)
    }

    /// Called from the macro expansion task.
    ///
    /// The caller is responsible for retrying if the update is cancelled by a write.
    pub fn update_def_map_for_all_crates_with_write_action_priority(
        &self,
        db: &RoverDb,
        multithread: bool,
    ) -> Vec<Arc<CrateDefMap>> {
        self.do_update_def_map_for_all_crates(db, multithread, None)
    }

    pub fn update_def_map_for_all_crates(
        &self,
        db: &RoverDb,
        multithread: bool,
    ) -> Vec<Arc<CrateDefMap>> {
        self.do_update_def_map_for_all_crates(db, multithread, None)
    }

    fn do_update_def_map_for_all_crates(
        &self,
        db: &RoverDb,
        multithread: bool,
        root_crate_ids: Option<&[CratePersistentId]>,
    ) -> Vec<Arc<CrateDefMap>> {
        if db.is_dumb_mode() {
            tracing::debug!(
                target: RESOLVE_LOG,
                "Can't update DefMaps in dumb mode; returning the existing ones"
            );
            return existing_def_maps(db, self, root_crate_ids);
        }
        let Some(_lock) = self.lock_def_maps_build() else {
            return existing_def_maps(db, self, root_crate_ids);
        };
        let result = DefMapUpdater::new(db, root_crate_ids, self, multithread).run();
        if root_crate_ids.is_none() {
            self.set_all_def_maps_up_to_date(db);
        }
        result
    }

    /// Acquires [`DefMapService::def_maps_build_lock`], checking for cancellation while waiting,
    /// so that a reader waiting for another reader's update never blocks a writer.
    ///
    /// Returns `None` if the current thread already holds the lock: waiting would never end.
    fn lock_def_maps_build(&self) -> Option<DefMapsBuildLockGuard<'_>> {
        if HOLDS_DEF_MAPS_BUILD_LOCK.with(Cell::get) {
            tracing::error!(target: RESOLVE_LOG, "Can't use resolve while building CrateDefMap");
            debug_assert!(false, "Can't use resolve while building CrateDefMap");
            return None;
        }
        let guard = loop {
            if let Some(guard) = self.def_maps_build_lock.try_lock_for(LOCK_POLL_INTERVAL) {
                break guard;
            }
            check_canceled_current();
        };
        HOLDS_DEF_MAPS_BUILD_LOCK.with(|holds| holds.set(true));
        Some(DefMapsBuildLockGuard { _guard: guard })
    }
}

fn def_maps_of(
    holders: &[Arc<DefMapHolder>],
) -> FxHashMap<CratePersistentId, Option<Arc<CrateDefMap>>> {
    holders
        .iter()
        .map(|holder| (holder.crate_id, holder.def_map()))
        .collect()
}

/// The already built def maps of the crates that [`DefMapUpdater`] would check.
fn existing_def_maps(
    db: &RoverDb,
    def_map_service: &DefMapService,
    root_crate_ids: Option<&[CratePersistentId]>,
) -> Vec<Arc<CrateDefMap>> {
    let top_sorted_crates = db.crate_graph().top_sorted_crates(db);
    let crates = crates_to_check(root_crate_ids, &top_sorted_crates);
    def_maps_for_crates(def_map_service, &crates)
}

fn def_maps_for_crates(
    def_map_service: &DefMapService,
    crates: &[CrateRef],
) -> Vec<Arc<CrateDefMap>> {
    crates
        .iter()
        .filter_map(|crate_| {
            let crate_id = crate_.id()?;
            def_map_service.get_def_map_holder(crate_id).def_map()
        })
        .collect()
}

pub fn force_rebuild_def_map_for_all_crates(db: &RoverDb, multithread: bool) {
    let def_map_service = db.def_map_service();
    if let Some(_lock) = def_map_service.lock_def_maps_build() {
        def_map_service.schedule_rebuild_all_def_maps();
    }
    def_map_service.do_update_def_map_for_all_crates(db, multithread, None);
}

pub fn force_rebuild_def_map_for_crate(db: &RoverDb, crate_id: CratePersistentId) {
    let def_map_service = db.def_map_service();
    if let Some(_lock) = def_map_service.lock_def_maps_build() {
        def_map_service.schedule_rebuild_def_map(crate_id);
    }
    def_map_service.do_update_def_map_for_all_crates(db, false, Some(&[crate_id]));
}

pub fn get_all_def_maps(db: &RoverDb) -> Vec<Arc<CrateDefMap>> {
    let def_map_service = db.def_map_service();
    db.crate_graph()
        .top_sorted_crates(db)
        .iter()
        .filter_map(|crate_| {
            let id = crate_.id()?;
            def_map_service.get_or_update_if_needed(db, id)
        })
        .collect()
}

/// The crates to check for update: all crates if `root_crate_ids` is `None`, otherwise the root
/// crates and all their dependencies.
fn crates_to_check(
    root_crate_ids: Option<&[CratePersistentId]>,
    top_sorted_crates: &[CrateRef],
) -> Vec<CrateRef> {
    let Some(root_crate_ids) = root_crate_ids else {
        return top_sorted_crates.to_vec();
    };
    let root_crates: Vec<&CrateRef> = root_crate_ids
        .iter()
        .filter_map(|&id| {
            top_sorted_crates
                .iter()
                .find(|crate_| crate_.id() == Some(id))
        })
        .collect();
    let mut crates: FxHashSet<CrateRef> = FxHashSet::default();
    for root_crate in &root_crates {
        crates.extend(root_crate.flat_dependencies().iter().cloned());
    }
    crates.extend(root_crates.into_iter().cloned());
    top_sort(&crates, top_sorted_crates)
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
        let top_sorted_crates = db.crate_graph().top_sorted_crates(db);
        let crates = crates_to_check(root_crate_ids, &top_sorted_crates);
        DefMapUpdater {
            db,
            def_map_service,
            multithread,
            pool: ResolveCommonThreadPool::get(),
            top_sorted_crates,
            crates,
            number_updated_crates: 0,
        }
    }

    fn run(&mut self) -> Vec<Arc<CrateDefMap>> {
        let start = Instant::now();
        self.do_run();
        let time = start.elapsed().as_millis();
        if self.number_updated_crates > 0 {
            let crates_count = if self.number_updated_crates == self.top_sorted_crates.len() {
                "all".to_owned()
            } else {
                self.number_updated_crates.to_string()
            };
            tracing::info!(
                target: RESOLVE_LOG,
                "Updated {crates_count} DefMaps in {time} ms"
            );
        }
        def_maps_for_crates(self.def_map_service, &self.crates)
    }

    fn do_run(&mut self) {
        check_canceled_current();

        let crates_to_check = self.find_crates_to_check();
        let crates_to_update = self.find_crates_to_update(crates_to_check);

        self.def_map_service
            .remove_stale_def_maps(&self.top_sorted_crates);
        if crates_to_update.is_empty() {
            return;
        }

        let crates_to_update_all =
            self.get_crates_to_update_with_reversed_dependencies(&crates_to_update);
        let built_def_maps = self.get_built_def_maps(&crates_to_update_all);

        let crates_to_update_all_sorted = top_sort(&crates_to_update_all, &self.top_sorted_crates);
        let pool = (self.multithread && crates_to_update_all_sorted.len() > 1).then_some(self.pool);
        let pool_for_macros = self.multithread.then_some(self.pool);
        self.number_updated_crates = crates_to_update_all_sorted.len();
        DefMapsBuilder::new(
            self.db,
            self.def_map_service,
            &crates_to_update_all_sorted,
            built_def_maps,
            pool,
            pool_for_macros,
        )
        .build();
    }

    fn find_crates_to_check(&self) -> Vec<(CrateRef, Arc<DefMapHolder>)> {
        let mut crates_to_check = Vec::new();
        for crate_ in &self.crates {
            let Some(crate_id) = crate_.id() else {
                continue;
            };
            let holder = self.def_map_service.get_def_map_holder(crate_id);
            if !holder.has_latest_stamp(self.db) {
                crates_to_check.push((crate_.clone(), holder));
            }
        }
        crates_to_check
    }

    fn find_crates_to_update(
        &self,
        crates_to_check: Vec<(CrateRef, Arc<DefMapHolder>)>,
    ) -> Vec<CrateRef> {
        let db = self.db;
        let crates_to_update = if self.multithread && crates_to_check.len() > 1 {
            let token = current_cancellation_token();
            let overrides = FeatureOverrides::current();
            filter_async(self.pool, crates_to_check, |(crate_, holder)| {
                overrides.scope(|| {
                    with_cancellation_token(token.clone(), || {
                        holder.update_should_rebuild(db, crate_)
                    })
                })
            })
        } else {
            crates_to_check
                .into_iter()
                .filter(|(crate_, holder)| holder.update_should_rebuild(db, crate_))
                .collect()
        };
        crates_to_update
            .into_iter()
            .map(|(crate_, _)| crate_)
            .collect()
    }

    fn get_crates_to_update_with_reversed_dependencies(
        &self,
        crates_to_update: &[CrateRef],
    ) -> FxHashSet<CrateRef> {
        let crates_to_update_with_reversed_dependencies =
            with_reversed_dependencies(crates_to_update);
        for crate_ in &crates_to_update_with_reversed_dependencies {
            let Some(crate_id) = crate_.id() else {
                continue;
            };
            // Schedule a rebuild for reverse dependencies of `crates_to_update`, so if the
            // current process is cancelled, they will be rebuilt next time.
            self.def_map_service
                .get_def_map_holder(crate_id)
                .set_should_rebuild(true);
        }
        // Crates from `crates_to_update_with_reversed_dependencies` not in `crates` will be
        // updated in future.
        self.crates
            .iter()
            .filter(|crate_| crates_to_update_with_reversed_dependencies.contains(*crate_))
            .cloned()
            .collect()
    }

    fn get_built_def_maps(
        &self,
        crates_to_update_all: &FxHashSet<CrateRef>,
    ) -> FxHashMap<CrateRef, Arc<CrateDefMap>> {
        self.crates
            .iter()
            .filter(|crate_| !crates_to_update_all.contains(*crate_))
            .filter_map(|crate_| {
                let crate_id = crate_.id()?;
                let def_map = self
                    .def_map_service
                    .get_def_map_holder(crate_id)
                    .def_map()?;
                Some((crate_.clone(), def_map))
            })
            .collect()
    }
}

fn with_reversed_dependencies(crates: &[CrateRef]) -> FxHashSet<CrateRef> {
    fn process_crate(crate_: &CrateRef, result: &mut FxHashSet<CrateRef>) {
        if crate_.id().is_none() || !result.insert(crate_.clone()) {
            return;
        }
        for reverse_dependency in crate_.reverse_dependencies() {
            process_crate(&reverse_dependency, result);
        }
    }

    let mut result = FxHashSet::default();
    for crate_ in crates {
        process_crate(crate_, &mut result);
    }
    result
}

fn top_sort(crates: &FxHashSet<CrateRef>, top_sorted_crates: &[CrateRef]) -> Vec<CrateRef> {
    if crates.len() <= 1 {
        crates.iter().cloned().collect()
    } else {
        top_sorted_crates
            .iter()
            .filter(|crate_| crates.contains(*crate_))
            .cloned()
            .collect()
    }
}

/// Does not preserve the order of elements.
fn filter_async<T: Send>(
    pool: &rayon::ThreadPool,
    elements: Vec<T>,
    predicate: impl Fn(&T) -> bool + Sync,
) -> Vec<T> {
    pool.install(|| {
        elements
            .into_par_iter()
            .filter(|element| predicate(element))
            .collect()
    })
}
