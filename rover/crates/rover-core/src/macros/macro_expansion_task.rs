//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/MacroExpansionTask.kt

use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use rover_base::bundle::RsBundle;
use rover_base::cancel::{CancellationToken, check_canceled};
use rover_base::ids::CratePersistentId;
use rover_base::mod_tracker::AtomicModificationCounter;
use rover_base::openapiext::{Testmark, is_unit_test_mode};
use rover_base::stdext::HashCode;
use rover_base::task_queue::{RsTask, TaskType};
use rover_db::RoverDb;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::macros::errors::MacroExpansionError;
use crate::macros::macro_expansion_file_system::MacroExpansionFileSystem;
use crate::macros::macro_expansion_manager::MACRO_LOG;
use crate::macros::macro_expansion_task_listener::MacroExpansionTaskFinished;
use crate::macros::shared_cache::{
    CrateExpansionFiles, ExpansionErrorCachePolicy, MacroExpansionFlushPlan,
    MacroExpansionSharedCache, extract_mix_hash_from_expansion_name,
};
use crate::persistent_caches::PersistentCaches;
use crate::resolve2::CrateDefMap;
use crate::resolve2::def_map_service::DefMapServiceExt;

/// How long the macros changed by an edit wait for further edits before they are processed:
/// each edit submits a new task, which cancels the waiting one.
const CHANGED_MACROS_DEBOUNCE: Duration = Duration::from_millis(150);

impl ExpansionErrorCachePolicy for MacroExpansionError {
    fn can_cache_error(&self) -> bool {
        MacroExpansionError::can_cache_error(self)
    }
}

/// Creates and deletes macro expansion files.
///
/// Macros are expanded while `CrateDefMap`s are built and saved to the
/// `MacroExpansionSharedCache`; the names of the expansion files (`<mix_hash>_<order>_<version>.rs`)
/// are generated statically at the same time. The task builds the `DefMap`s of all crates and
/// then, outside of any snapshot, creates the files required by
/// `CrateDefMap::expansion_name_to_macro_call` and deletes the stale ones, taking expansions from
/// the cache. Expansion files are linked with macro calls through `MacroIndex`.
///
/// A typical path of an expansion file is
/// `/rust_expanded_macros/<random_project_id>/<crate_id>/a/b/<mix_hash>_<order>_<version>.rs`.
/// The format is relied upon by `DefCollector::record_expansion_file_name`,
/// `expansion_name_to_path`, `ExpandedMacroStorageExt::extract_mix_hash_and_macro_storage_version`,
/// `MacroExpansionManager::get_crate_for_expansion_file` and
/// `MacroExpansionFileSystem::collect_existing_files`.
pub struct MacroExpansionTask {
    db: Weak<RoverDb>,
    modification_tracker: Arc<AtomicModificationCounter>,
    last_updated_macros_at: Arc<Mutex<FxHashMap<CratePersistentId, i64>>>,
    project_directory_name: String,
    task_type: TaskType,
}

impl MacroExpansionTask {
    pub const MOVE_TO_THE_SAME_DIR: Testmark = Testmark::new("MoveToTheSameDir");

    pub fn new(
        db: Weak<RoverDb>,
        modification_tracker: Arc<AtomicModificationCounter>,
        last_updated_macros_at: Arc<Mutex<FxHashMap<CratePersistentId, i64>>>,
        project_directory_name: String,
        task_type: TaskType,
    ) -> MacroExpansionTask {
        MacroExpansionTask {
            db,
            modification_tracker,
            last_updated_macros_at,
            project_directory_name,
            task_type,
        }
    }

    /// The body of the task: builds the `DefMap`s of all crates and brings the expansion files
    /// in sync with them.
    pub fn expand_macros(&self, db: &RoverDb) {
        let start = Instant::now();
        let all_def_maps = db
            .def_map_service()
            .update_def_map_for_all_crates_with_write_action_priority(db, true);
        tracing::debug!(
            target: MACRO_LOG,
            "Finished building DefMaps for all crates in {} ms",
            start.elapsed().as_millis()
        );

        let start = Instant::now();
        self.update_macros_files(db, &all_def_maps);
        tracing::debug!(
            target: MACRO_LOG,
            "Finished macro expansion task in {} ms",
            start.elapsed().as_millis()
        );
    }

    /// Creates the expansion files required by the `DefMap`s that changed since the last update
    /// and deletes stale ones, including the directories of crates that no longer exist.
    fn update_macros_files(&self, db: &RoverDb, all_def_maps: &[Arc<CrateDefMap>]) {
        let expansion_files: Vec<CrateExpansionFiles> = all_def_maps
            .iter()
            .map(|def_map| CrateExpansionFiles {
                crate_id: def_map.crate_,
                timestamp: def_map.expansions_stamp(),
                expansion_names: def_map
                    .expansion_name_to_macro_call
                    .read()
                    .keys()
                    .map(|name| name.to_string())
                    .collect(),
            })
            .collect();

        let fs = MacroExpansionFileSystem::get_instance(db);
        let cache = MacroExpansionSharedCache::<MacroExpansionError>::get_instance(db);
        let mut last_updated_macros_at = self.last_updated_macros_at.lock().clone();
        let plan = MacroExpansionFlushPlan::new(
            &fs,
            &cache,
            &self.project_directory_name,
            &expansion_files,
            &last_updated_macros_at,
        );

        let mod_count = fs.modification_tracker().get();
        if let Err(error) = plan.flush_to_db(db, &mut last_updated_macros_at) {
            tracing::error!(target: MACRO_LOG, "Failed to update macro expansion files: {error}");
            return;
        }
        *self.last_updated_macros_at.lock() = last_updated_macros_at;

        let live: FxHashSet<HashCode> = expansion_files
            .iter()
            .flat_map(|it| &it.expansion_names)
            .filter_map(|name| extract_mix_hash_from_expansion_name(name))
            .collect();
        cache.collect_garbage(|hash| live.contains(&hash));
        if let Some(persistent_caches) = db.try_service::<PersistentCaches>() {
            persistent_caches.save_after_load();
        }

        if fs.modification_tracker().get() != mod_count {
            self.modification_tracker.increment();
        }
    }
}

impl RsTask for MacroExpansionTask {
    fn title(&self) -> String {
        RsBundle::message("progress.title.expanding.rust.macros", &[])
    }

    fn task_type(&self) -> TaskType {
        self.task_type
    }

    fn progress_bar_show_delay(&self) -> u32 {
        match self.task_type {
            TaskType::MacrosUnprocessed => 0,
            _ => 2000,
        }
    }

    fn wait_for_smart_mode(&self) -> bool {
        true
    }

    fn run_sync_in_unit_tests(&self) -> bool {
        true
    }

    fn run(&mut self, indicator: &CancellationToken) {
        check_canceled(indicator);
        if self.task_type == TaskType::MacrosFull && !is_unit_test_mode() {
            debounce(indicator);
        }
        if let Some(db) = self.db.upgrade() {
            self.expand_macros(&db);
        }
    }

    fn on_finished(&mut self) {
        if let Some(db) = self.db.upgrade() {
            MacroExpansionTaskFinished::emit(&db);
        }
    }
}

/// Waits for [`CHANGED_MACROS_DEBOUNCE`] unless `indicator` is cancelled first.
fn debounce(indicator: &CancellationToken) {
    const POLL_INTERVAL: Duration = Duration::from_millis(10);
    let deadline = Instant::now() + CHANGED_MACROS_DEBOUNCE;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        thread::sleep(left.min(POLL_INTERVAL));
        check_canceled(indicator);
    }
}
