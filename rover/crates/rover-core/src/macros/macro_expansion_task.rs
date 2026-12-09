//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/MacroExpansionTask.kt

use std::sync::{Arc, Weak};

use parking_lot::Mutex;
use rover_base::bundle::RsBundle;
use rover_base::cancel::CancellationToken;
use rover_base::ids::CratePersistentId;
use rover_base::mod_tracker::AtomicModificationCounter;
use rover_base::openapiext::Testmark;
use rover_base::task_queue::{RsTask, TaskType};
use rover_db::RoverDb;
use rustc_hash::FxHashMap;

use crate::macros::macro_expansion_task_listener::MacroExpansionTaskFinished;
use crate::resolve2::CrateDefMap;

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

    /// Creates the expansion files required by the `DefMap`s that changed since the last update
    /// and deletes stale ones, including the directories of crates that no longer exist.
    fn update_macros_files(&self, db: &RoverDb, all_def_maps: &[Arc<CrateDefMap>]) {
        todo!()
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
        todo!()
    }

    fn on_finished(&mut self) {
        if let Some(db) = self.db.upgrade() {
            MacroExpansionTaskFinished::emit(&db);
        }
    }
}
