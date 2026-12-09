//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/MacroExpansionManager.kt

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Weak};

use parking_lot::{Mutex, RwLock};
use rover_base::ids::{CratePersistentId, FileId};
use rover_base::mod_tracker::AtomicModificationCounter;
use rover_base::openapiext::{RsPathManager, Testmark};
use rover_base::vfs::VfsPath;
use rover_cargo::project::model::{CargoEventListener, CargoProject, CargoProjectsService};
use rover_cargo::project::settings::MacroExpansionEngine;
use rover_db::events::SubscriptionId;
use rover_db::macro_overlay::MacroExpansionOverlay;
use rover_db::{Deps, RoverDb};
use rover_syntax::generated::nodes::RsMacroCall;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::macros::errors::GetMacroExpansionError;
use crate::macros::macro_expansion::MacroExpansion;
use crate::macros::rs_expanded_element::{AnyRsExpandedElement, RsExpandedElement};
use crate::psi::element::{AnyRsElement, ExpansionContextProvider, PsiNode};
use crate::psi::ext::AnyRsPossibleMacroCall;
use crate::psi::rs_file::RsFile;

/// The `tracing` target of the macro expansion engine.
pub const MACRO_LOG: &str = "org.rust.macros";

const CORRUPTION_MARKER_NAME: &str = "corruption.marker";

/// The result of [`MacroExpansionManager::get_expansion_for`] together with what it depends
/// on, IntelliJ's `CachedValueProvider.Result`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacroExpansionCachedResult {
    pub value: Result<MacroExpansion, GetMacroExpansionError>,
    /// The modification trackers the result depends on; `None` if the result must not be
    /// cached at all (IntelliJ's `ModificationTracker.EVER_CHANGED`).
    pub deps: Option<Deps>,
}

impl MacroExpansionCachedResult {
    pub fn new(
        value: Result<MacroExpansion, GetMacroExpansionError>,
        deps: Deps,
    ) -> MacroExpansionCachedResult {
        MacroExpansionCachedResult {
            value,
            deps: Some(deps),
        }
    }

    pub fn ever_changed(
        value: Result<MacroExpansion, GetMacroExpansionError>,
    ) -> MacroExpansionCachedResult {
        MacroExpansionCachedResult { value, deps: None }
    }
}

/// The macro expansion engine of a project, registered as a service of [`RoverDb`].
///
/// Macros are expanded while `DefMap`s are built; a [`MacroExpansionTask`] then materializes
/// the expansions of top-level macro calls as files of the [`MacroExpansionFileSystem`] under
/// `/rust_expanded_macros/<project_dir>`. Other macro calls are expanded to in-memory files.
///
/// [`MacroExpansionTask`]: crate::macros::macro_expansion_task::MacroExpansionTask
/// [`MacroExpansionFileSystem`]: crate::macros::macro_expansion_file_system::MacroExpansionFileSystem
pub struct MacroExpansionManager {
    dirs: RwLock<Option<Dirs>>,
    /// Assigned once the expansion storage is loaded.
    inner: RwLock<Option<Arc<MacroExpansionServiceImplInner>>>,
    is_disposed: AtomicBool,
}

/// The persisted state of the [`MacroExpansionManager`]: the name of the directory of the
/// project expansions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistentState {
    pub directory_name: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct MacroExpansionManagerTestmarks;

impl MacroExpansionManagerTestmarks {
    pub const TOO_DEEP_EXPANSION: Testmark = Testmark::new("TooDeepExpansion");
}

impl MacroExpansionManager {
    pub fn new() -> MacroExpansionManager {
        MacroExpansionManager {
            dirs: RwLock::new(None),
            inner: RwLock::new(None),
            is_disposed: AtomicBool::new(false),
        }
    }

    /// Whether `file` is a file of the macro expansion file system.
    pub fn is_expansion_file(db: &RoverDb, file: FileId) -> bool {
        db.file_path(file)
            .is_some_and(|path| MacroExpansionOverlay::is_expansion_path(&path))
    }

    /// Marks the expansion storage as corrupted, so that it is cleaned on the next start.
    pub fn invalidate_caches() -> io::Result<()> {
        todo!()
    }

    /// Cleans the expansion storage if it was marked as corrupted.
    pub fn check_invalidated_storage() {
        todo!()
    }

    pub fn get_state(&self) -> PersistentState {
        PersistentState {
            directory_name: self
                .dirs
                .read()
                .as_ref()
                .map(|dirs| dirs.project_dir_name.clone()),
        }
    }

    /// Saves the expansion storage of the project if it changed since the last save.
    pub fn save(&self, db: &RoverDb) -> io::Result<()> {
        todo!()
    }

    /// Loads the expansion storage of the project from the directory of `state` (or a fresh
    /// one) and starts the engine.
    pub fn load_state(&self, db: &RoverDb, state: PersistentState) {
        todo!()
    }

    pub fn no_state_loaded(&self, db: &RoverDb) {
        self.load_state(db, PersistentState::default());
    }

    /// The directory of the expansion files of the project, which must be indexed.
    pub fn indexable_directory(&self) -> Option<VfsPath> {
        todo!()
    }

    /// The expansion of `call`: the `include!`d file for `include!` calls, the expansion file
    /// for top-level macro calls and an in-memory expansion otherwise.
    pub fn get_expansion_for(
        &self,
        db: &RoverDb,
        call: &AnyRsPossibleMacroCall,
    ) -> MacroExpansionCachedResult {
        todo!()
    }

    /// The macro call `element` is directly expanded from.
    pub fn get_expanded_from(
        &self,
        db: &RoverDb,
        element: &AnyRsExpandedElement,
    ) -> Option<AnyRsPossibleMacroCall> {
        todo!()
    }

    /// The `include!` macro call `file` is included by.
    pub fn get_included_from(&self, db: &RoverDb, file: &RsFile) -> Option<PsiNode<RsMacroCall>> {
        todo!()
    }

    /// The context of the macro call the expansion file `stub_parent` is expanded from, an
    /// optimized equivalent of `get_expanded_from(...)?.context_to_set_for_expansion(db)`.
    pub fn get_context_of_macro_call_expanded_from(
        &self,
        db: &RoverDb,
        stub_parent: &RsFile,
    ) -> Option<AnyRsElement> {
        todo!()
    }

    pub fn is_expansion_file_of_current_project(&self, db: &RoverDb, file: FileId) -> bool {
        todo!()
    }

    /// The crate the expansion file `file` belongs to.
    pub fn get_crate_for_expansion_file(
        &self,
        db: &RoverDb,
        file: FileId,
    ) -> Option<CratePersistentId> {
        todo!()
    }

    /// Drops all expansions and expands all macros again.
    pub fn reexpand(&self, db: &RoverDb) {
        todo!()
    }

    pub fn macro_expansion_mode(&self, db: &RoverDb) -> MacroExpansionMode {
        todo!()
    }

    /// Starts the engine in unit tests with expansions of macros in `mode`, stored in
    /// `cache_directory` (a fresh directory if empty).
    pub fn set_unit_test_expansion_mode_and_directory(
        &self,
        db: &RoverDb,
        mode: MacroExpansionScope,
        cache_directory: &str,
        clear_cache_before_dispose: bool,
    ) -> MacroExpansionUnitTestDisposable {
        todo!()
    }

    /// Synchronously expands the macros changed since the last update, in unit tests.
    pub fn update_in_unit_test_mode(&self, db: &RoverDb) {
        todo!()
    }

    pub fn set_macro_expansion_enabled(&self, enabled: bool) {
        todo!()
    }

    pub fn dispose(&self, db: &RoverDb) {
        todo!()
    }
}

impl Default for MacroExpansionManager {
    fn default() -> MacroExpansionManager {
        MacroExpansionManager::new()
    }
}

impl ExpansionContextProvider for MacroExpansionManager {
    fn file_context(&self, db: &RoverDb, file_id: FileId) -> Option<AnyRsElement> {
        todo!()
    }
}

/// Stops the engine started by
/// [`MacroExpansionManager::set_unit_test_expansion_mode_and_directory`].
#[must_use = "the engine must be disposed at the end of the test"]
pub struct MacroExpansionUnitTestDisposable {
    save_cache_on_dispose: bool,
    clear_cache_before_dispose: bool,
}

impl MacroExpansionUnitTestDisposable {
    /// Waits for running macro expansion tasks, then saves (or deletes) the expansion storage
    /// and releases the expansion directory.
    pub fn dispose(self, db: &RoverDb) {
        todo!()
    }
}

/// The directory of the macro expansion storage.
pub fn get_base_macro_dir() -> Option<PathBuf> {
    RsPathManager::plugin_dir_in_system().map(|dir| dir.join("macros"))
}

/// The files of the expansion storage of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Dirs {
    data_file: PathBuf,
    project_dir_name: String,
}

impl Dirs {
    /// The path of the project expansions in the macro expansion file system.
    fn expansion_dir_path(&self) -> String {
        format!(
            "/{}/{}",
            crate::macros::macro_expansion_file_system::MACRO_EXPANSION_VFS_ROOT,
            self.project_dir_name
        )
    }
}

/// The macro expansion engine once its storage is loaded.
#[allow(dead_code)]
struct MacroExpansionServiceImplInner {
    dirs: Dirs,
    /// The path of the project expansions in the macro expansion file system.
    expansions_dir_vi: String,
    /// Incremented whenever expansion files change.
    modification_tracker: Arc<AtomicModificationCounter>,
    last_saved_storage_mod_count: AtomicU64,
    /// The `DefMap` timestamps of the last expansion update of each crate.
    last_updated_macros_at: Arc<Mutex<FxHashMap<CratePersistentId, i64>>>,
    /// The scope of macros expanded in unit tests.
    macro_expansion_mode: RwLock<MacroExpansionScope>,
    enabled_in_unit_tests: AtomicBool,
    /// The macros to process once the current write transaction is applied.
    should_process_changed_macros_on_write_action_finish: Mutex<ChangedMacrosScope>,
    subscriptions: Mutex<Vec<SubscriptionId>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(dead_code)]
enum ChangedMacrosScope {
    None,
    Changed,
    Unprocessed,
}

/// Ensures that the [`MacroExpansionManager`] is loaded once Cargo projects are, so that the
/// expansion directory is indexed.
pub struct MacroExpansionManagerWaker {
    db: Weak<RoverDb>,
}

impl MacroExpansionManagerWaker {
    pub fn new(db: Weak<RoverDb>) -> MacroExpansionManagerWaker {
        MacroExpansionManagerWaker { db }
    }
}

impl CargoEventListener for MacroExpansionManagerWaker {
    fn cargo_projects_updated(
        &self,
        _service: &dyn CargoProjectsService,
        projects: &[Arc<CargoProject>],
    ) {
        todo!()
    }
}

pub trait MacroExpansionManagerExt {
    /// Records that the element is expanded from `call`, for in-memory expansions.
    fn set_expanded_from(&self, db: &RoverDb, call: &AnyRsPossibleMacroCall);
}

impl<T: RsExpandedElement + ?Sized> MacroExpansionManagerExt for T {
    fn set_expanded_from(&self, db: &RoverDb, call: &AnyRsPossibleMacroCall) {
        todo!()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MacroExpansionScope {
    All,
    Workspace,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MacroExpansionMode {
    Disabled,
    Old,
    New { scope: MacroExpansionScope },
}

impl MacroExpansionMode {
    pub const DISABLED: MacroExpansionMode = MacroExpansionMode::Disabled;
    pub const OLD: MacroExpansionMode = MacroExpansionMode::Old;
    pub const NEW_ALL: MacroExpansionMode = MacroExpansionMode::New {
        scope: MacroExpansionScope::All,
    };
}

impl From<MacroExpansionEngine> for MacroExpansionMode {
    fn from(engine: MacroExpansionEngine) -> MacroExpansionMode {
        match engine {
            MacroExpansionEngine::Disabled => MacroExpansionMode::DISABLED,
            MacroExpansionEngine::Old | MacroExpansionEngine::New => MacroExpansionMode::NEW_ALL,
        }
    }
}

/// The [`MacroExpansionManager`] of the project.
pub fn macro_expansion_manager(db: &RoverDb) -> Arc<MacroExpansionManager> {
    db.service_or_register(|| Arc::new(MacroExpansionManager::new()))
}

/// The [`MacroExpansionManager`] of the project, if it is already created.
pub fn macro_expansion_manager_if_created(db: &RoverDb) -> Option<Arc<MacroExpansionManager>> {
    db.try_service::<MacroExpansionManager>()
}
