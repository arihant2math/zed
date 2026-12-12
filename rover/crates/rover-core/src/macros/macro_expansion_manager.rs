//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/MacroExpansionManager.kt

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, DefaultHasher, Hash, Hasher};
use std::io::{self, Read, Write};
use std::marker::PhantomData;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use parking_lot::{Mutex, RwLock};
use rover_base::bundle::RsBundle;
use rover_base::cancel::CancellationToken;
use rover_base::constants::RUST_FILE_SIZE_LIMIT_FOR_INTELLISENSE;
use rover_base::experiments::RsExperiments;
use rover_base::ids::{CratePersistentId, FileId, TreeId};
use rover_base::mod_tracker::AtomicModificationCounter;
use rover_base::openapiext::{RsPathManager, Testmark, is_unit_test_mode, test_assert};
use rover_base::stdext::HashCode;
use rover_base::stdext::io::invalid_data;
use rover_base::task_queue::{RsProjectTaskQueueService, RsTask, TaskType};
use rover_base::user_data::Key;
use rover_base::vfs::VfsPath;
use rover_cargo::project::model::{CargoEventListener, CargoProject, CargoProjectsService};
use rover_cargo::project::settings::{
    DynSettingsChangedEvent, MacroExpansionEngine, RustProjectSettings, RustProjectSettingsService,
    SettingsListenerId,
};
use rover_cargo::project::workspace::PackageOrigin;
use rover_db::events::{CargoProjectsChanged, RustPsiChanged, SubscriptionId};
use rover_db::files::FileKind;
use rover_db::macro_overlay::MacroExpansionOverlay;
use rover_db::{CacheKey, CacheNs, Deps, Rebind, Relocate, RoverDb, TreeRelocation};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsMacroCall, RsMetaItem};
use rover_syntax::parser::MacroExpansionContext;
use rover_syntax::ptr::SyntaxNodePtr;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rustc_hash::{FxHashMap, FxHasher};
use serde::{Deserialize, Serialize};

use crate::crate_::CrateRef;
use crate::crate_::crate_graph_service::CrateGraphServiceExt;
use crate::macros::errors::{
    GetMacroExpansionError, GetMacroExpansionErrorExt, MacroExpansionAndParsingError,
    MacroExpansionError, ProcMacroExpansionError, ResolveMacroWithoutPsiError,
};
use crate::macros::macro_expander::FunctionLikeMacroExpander;
use crate::macros::macro_expansion::{
    MacroExpansion, MacroExpansionKind, MacroExpansionMacroExpanderExt,
    MacroExpansionRsPossibleMacroCallExt, expansion_mix_hash, get_expansion_from_expanded_file,
};
use crate::macros::macro_expansion_file_system::{
    FsDir, FsItem, MACRO_EXPANSION_VFS_ROOT, MacroExpansionFileSystem, MacroExpansionVfsBatch,
    expansion_name_to_path,
};
use crate::macros::macro_expansion_task::MacroExpansionTask;
use crate::macros::macro_expansion_task_listener::MacroExpansionTaskFinished;
use crate::macros::memory_expansion_files::{MemoryExpansionFiles, is_memory_expansion_file};
use crate::macros::proc::proc_macro_application_service::ProcMacroApplicationService;
use crate::macros::range_map::RangeMap;
use crate::macros::rs_expanded_element::{
    AnyRsExpandedElement, RsExpandedElement, RsExpandedElementRsFileExt,
};
use crate::macros::rs_macro_data::RsMacroData;
use crate::macros::rs_macro_data_with_hash::RsMacroDataWithHash;
use crate::macros::shared_cache::{
    ExpansionErrorCachePolicy, MacroExpansionSharedCache, extract_mix_hash_from_expansion_name,
};
use crate::psi::element::{
    AnyRsElement, AnyRsMod, ExpansionContextProvider, FromPsiNode, PsiElement, PsiNode, RsElement,
};
use crate::psi::ext::{
    AnyRsAttrProcMacroOwner, AnyRsPossibleMacroCall, CfgUtilsExt, PsiElementExt,
    RsDocAndAttributeOwner, RsDocAndAttributeOwnerExt, RsElementExt, RsMacroCallExt,
    RsPossibleMacroCallBodyExt, RsPossibleMacroCallExt, RsPossibleMacroCallKind,
};
use crate::psi::proc_macro_attribute::ProcMacroAttribute;
use crate::psi::rs_file::RsFile;
use crate::psi::rs_proc_macro_kind::RsProcMacroKind;
use crate::psi::rs_proc_macro_psi_util::RsProcMacroPsiUtil;
use crate::psi::rs_psi_manager::{RsPsiManager, rust_structure_or_any_psi_modification_tracker};
use crate::resolve2::crate_def_map::{CrateDefMap, MacroIndex};
use crate::resolve2::def_map_service::DefMapServiceExt;
use crate::resolve2::facade_resolve::{
    FacadeResolvePsiElementExt, FileInclusionPoint, RsModInfo, find_file_inclusion_points_for,
    get_mod_info,
};
use crate::stubs::common::{RsAttrProcMacroOwnerPsiOrStub, RsAttributeOwnerPsiOrStub};
use crate::stubs::stub_implementations::RsStubPayload;

/// The `tracing` target of the macro expansion engine.
pub const MACRO_LOG: &str = "org.rust.macros";

const CORRUPTION_MARKER_NAME: &str = "corruption.marker";

/// The expansion storages of projects that were not opened for this long are deleted.
const MAX_STORAGE_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// The expansion storages of the least recently opened projects are deleted beyond this total
/// size.
const MAX_TOTAL_STORAGE_SIZE: u64 = 2 * 1024 * 1024 * 1024;

const RS_EXPANSION_RESULT: CacheNs = CacheNs::new("org.rust.lang.core.macros.RS_EXPANSION_RESULT");
const GET_EXPANDED_FROM_KEY: CacheNs = CacheNs::new("GET_EXPANDED_FROM_KEY");
const GET_INCLUDED_FROM_KEY: CacheNs = CacheNs::new("GET_INCLUDED_FROM_KEY");
const GET_CONTEXT_OF_MACRO_CALL_EXPANDED_FROM_KEY: CacheNs =
    CacheNs::new("GET_CONTEXT_OF_MACRO_CALL_EXPANDED_FROM_KEY");
const IS_INCLUDED_BY_INCLUDE_MACRO_KEY: CacheNs = CacheNs::new("IS_INCLUDED_BY_INCLUDE_MACRO_KEY");

/// The macro calls the elements of an in-memory expansion are expanded from, by element.
static RS_EXPANSION_MACRO_CALL: Key<Mutex<FxHashMap<SyntaxNodePtr, AnyRsPossibleMacroCall>>> =
    Key::new("org.rust.lang.core.psi.RS_EXPANSION_MACRO_CALL");

/// The number of in-memory expansions an in-memory expansion file is nested in.
static MACRO_EXPANSION_DEPTH: Key<u32> =
    Key::new("org.rust.lang.core.macros.MACRO_EXPANSION_DEPTH");

static INVALIDATED_STORAGE_LOCK: Mutex<()> = Mutex::new(());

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
        let marker = corruption_marker_file();
        if let Some(parent) = marker.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&marker)?;
        Ok(())
    }

    /// Cleans the expansion storage if it was marked as corrupted.
    pub fn check_invalidated_storage() {
        let _guard = INVALIDATED_STORAGE_LOCK.lock();
        if corruption_marker_file().exists()
            && let Err(error) = clean_directory(&base_macro_dir())
        {
            tracing::warn!(target: MACRO_LOG, "{error}");
        }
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
        match self.inner() {
            Some(inner) => inner.save(db),
            None => Ok(()),
        }
    }

    /// Loads the expansion storage of the project from the directory of `state` (or a fresh
    /// one) and starts the engine.
    pub fn load_state(&self, db: &RoverDb, state: PersistentState) {
        // Initialized manually by `set_unit_test_expansion_mode_and_directory`
        if is_unit_test_mode() {
            return;
        }
        if self.inner.read().is_some() {
            tracing::debug!(target: MACRO_LOG, "MacroExpansionManager is already loaded");
            return;
        }

        let dirs = update_dirs(state.directory_name.as_deref());
        *self.dirs.write() = Some(dirs.clone());

        tracing::debug!(target: MACRO_LOG, "Loading MacroExpansionManager");
        let inner = MacroExpansionServiceImplInner::build(db, dirs);
        tracing::debug!(target: MACRO_LOG, "Loading MacroExpansionManager - data loaded");

        if self.is_disposed.load(Ordering::Acquire) {
            return;
        }
        *self.inner.write() = Some(inner.clone());
        self.register_expansion_context_provider(db);
        update_psi_manager_expansion_mode(db, inner.is_expansion_mode_new(db));
        inner.state_loaded(db);
    }

    pub fn no_state_loaded(&self, db: &RoverDb) {
        self.load_state(db, PersistentState::default());
    }

    /// The directory of the expansion files of the project, which must be indexed.
    pub fn indexable_directory(&self) -> Option<VfsPath> {
        self.inner()
            .map(|inner| MacroExpansionOverlay::vfs_path(&inner.expansions_dir_vi))
    }

    /// The expansion of `call`: the `include!`d file for `include!` calls, the expansion file
    /// for top-level macro calls and an in-memory expansion otherwise.
    pub fn get_expansion_for(
        &self,
        db: &RoverDb,
        call: &AnyRsPossibleMacroCall,
    ) -> MacroExpansionCachedResult {
        if let AnyRsPossibleMacroCall::MacroCall(macro_call) = call
            && macro_call.macro_name(db) == "include"
        {
            return self.expand_include_macro_call(db, macro_call);
        }
        if let Some(inner) = self.inner() {
            return inner.get_expansion_for(db, call);
        }
        if is_unit_test_mode()
            && let AnyRsPossibleMacroCall::MacroCall(macro_call) = call
        {
            return expand_macro_old(db, macro_call);
        }
        MacroExpansionCachedResult::new(
            Err(GetMacroExpansionError::MacroExpansionEngineIsNotReady),
            Deps::RUST_STRUCTURE,
        )
    }

    fn expand_include_macro_call(
        &self,
        db: &RoverDb,
        call: &PsiNode<RsMacroCall>,
    ) -> MacroExpansionCachedResult {
        MacroExpansionCachedResult::new(
            self.expand_include_macro_call_to_items(db, call),
            rust_structure_or_any_psi_modification_tracker(db, call),
        )
    }

    fn expand_include_macro_call_to_items(
        &self,
        db: &RoverDb,
        call: &PsiNode<RsMacroCall>,
    ) -> Result<MacroExpansion, GetMacroExpansionError> {
        let including_file = call
            .find_including_file(db)
            .ok_or(GetMacroExpansionError::IncludingFileNotFound)?;
        if self.get_included_from(db, &including_file).as_ref() != Some(call)
            && !is_additional_include_site(db, &including_file, call)
        {
            return Err(GetMacroExpansionError::FileIncludedIntoMultiplePlaces);
        }
        let elements = including_file.stub_children_of_type::<AnyRsExpandedElement>(db);
        Ok(MacroExpansion::new(
            including_file,
            MacroExpansionKind::Items { elements },
        ))
    }

    /// The macro call `element` is directly expanded from.
    pub fn get_expanded_from(
        &self,
        db: &RoverDb,
        element: &AnyRsExpandedElement,
    ) -> Option<AnyRsPossibleMacroCall> {
        // For in-memory expansions
        if let Some(call) = in_memory_expanded_from(db, element) {
            return Some(call);
        }
        if let Some(file) = RsFile::from_psi_node(element.stub_parent(db)?)
            && let Some(expansion) = file
                .file_id()
                .and_then(|it| MemoryExpansionFiles::find(db, it))
        {
            return Some(expansion.call.clone());
        }
        let inner = self.inner()?;
        if inner.is_expansion_mode_new(db) {
            inner.get_expanded_from(db, element)
        } else {
            None
        }
    }

    /// The `include!` macro call `file` is included by.
    pub fn get_included_from(&self, db: &RoverDb, file: &RsFile) -> Option<PsiNode<RsMacroCall>> {
        self.inner()?.get_included_from(db, file)
    }

    /// The context of the macro call the expansion file `stub_parent` is expanded from, an
    /// optimized equivalent of `get_expanded_from(...)?.context_to_set_for_expansion(db)`.
    pub fn get_context_of_macro_call_expanded_from(
        &self,
        db: &RoverDb,
        stub_parent: &RsFile,
    ) -> Option<AnyRsElement> {
        if let Some(expansion) = stub_parent
            .file_id()
            .and_then(|file_id| MemoryExpansionFiles::find(db, file_id))
        {
            return expansion.context(db);
        }
        let inner = self.inner()?;
        if inner.is_expansion_mode_new(db) {
            inner.get_context_of_macro_call_expanded_from(db, stub_parent)
        } else {
            None
        }
    }

    pub fn is_expansion_file_of_current_project(&self, db: &RoverDb, file: FileId) -> bool {
        self.inner()
            .is_some_and(|inner| inner.is_expansion_file_of_current_project(db, file))
    }

    /// The crate the expansion file `file` belongs to.
    pub fn get_crate_for_expansion_file(
        &self,
        db: &RoverDb,
        file: FileId,
    ) -> Option<CratePersistentId> {
        if let Some(expansion) = MemoryExpansionFiles::find(db, file) {
            return expansion.call.containing_crate(db).id();
        }
        self.inner()?
            .get_crate_for_expansion_file(db, file)
            .map(|(crate_id, _)| crate_id)
    }

    /// Drops all expansions and expands all macros again.
    pub fn reexpand(&self, db: &RoverDb) {
        if let Some(inner) = self.inner() {
            inner.reexpand(db);
        }
    }

    pub fn macro_expansion_mode(&self, db: &RoverDb) -> MacroExpansionMode {
        self.inner()
            .map_or(MacroExpansionMode::OLD, |inner| inner.expansion_mode(db))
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
        if !is_unit_test_mode() {
            tracing::error!(
                target: MACRO_LOG,
                "The unit test expansion mode is set outside of unit tests"
            );
        }
        let dirs = update_dirs(Some(cache_directory).filter(|it| !it.is_empty()));
        let inner = MacroExpansionServiceImplInner::build(db, dirs.clone());
        *inner.macro_expansion_mode.write() = mode;
        inner.enabled_in_unit_tests.store(true, Ordering::Release);

        *self.dirs.write() = Some(dirs);
        *self.inner.write() = Some(inner.clone());
        self.register_expansion_context_provider(db);
        update_psi_manager_expansion_mode(db, inner.is_expansion_mode_new(db));

        inner.setup_listeners(db);
        MacroExpansionUnitTestDisposable {
            save_cache_on_dispose: !cache_directory.is_empty(),
            clear_cache_before_dispose,
            inner,
        }
    }

    /// Synchronously expands the macros changed since the last update, in unit tests.
    pub fn update_in_unit_test_mode(&self, db: &RoverDb) {
        if let Some(inner) = self.inner() {
            inner.process_changed_macros(db);
        }
    }

    pub fn set_macro_expansion_enabled(&self, enabled: bool) {
        if let Some(inner) = self.inner() {
            inner
                .enabled_in_unit_tests
                .store(enabled, Ordering::Release);
        }
    }

    pub fn dispose(&self, db: &RoverDb) {
        if let Some(inner) = self.inner() {
            inner.dispose(db);
        }
        self.is_disposed.store(true, Ordering::Release);
    }

    fn inner(&self) -> Option<Arc<MacroExpansionServiceImplInner>> {
        self.inner.read().clone()
    }

    /// Registers the manager of `db` as the provider of the contexts of expansion files.
    pub(crate) fn register_expansion_context_provider(&self, db: &RoverDb) {
        let Some(manager) = macro_expansion_manager_if_created(db) else {
            return;
        };
        if std::ptr::eq(Arc::as_ptr(&manager), self) {
            let provider: Arc<dyn ExpansionContextProvider> = manager;
            db.register_service(provider);
        }
    }
}

impl Default for MacroExpansionManager {
    fn default() -> MacroExpansionManager {
        MacroExpansionManager::new()
    }
}

impl ExpansionContextProvider for MacroExpansionManager {
    fn file_context(&self, db: &RoverDb, file_id: FileId) -> Option<AnyRsElement> {
        let file = RsFile::from_file_id(db, file_id)?;
        if let Some(context) = self.get_context_of_macro_call_expanded_from(db, &file) {
            return Some(context);
        }
        if is_included_by_include_macro(db, &file) {
            let call = self.get_included_from(db, &file)?;
            return call.containing_mod(db).map(AnyRsElement::from);
        }
        None
    }
}

/// Stops the engine started by
/// [`MacroExpansionManager::set_unit_test_expansion_mode_and_directory`].
#[must_use = "the engine must be disposed at the end of the test"]
pub struct MacroExpansionUnitTestDisposable {
    save_cache_on_dispose: bool,
    clear_cache_before_dispose: bool,
    inner: Arc<MacroExpansionServiceImplInner>,
}

impl MacroExpansionUnitTestDisposable {
    /// Waits for running macro expansion tasks, then saves (or deletes) the expansion storage
    /// and releases the expansion directory.
    pub fn dispose(self, db: &RoverDb) {
        self.inner.dispose_unit_test(
            db,
            self.save_cache_on_dispose,
            self.clear_cache_before_dispose,
        );
        let Some(manager) = macro_expansion_manager_if_created(db) else {
            return;
        };
        let mut inner = manager.inner.write();
        if inner
            .as_ref()
            .is_some_and(|it| Arc::ptr_eq(it, &self.inner))
        {
            *inner = None;
            *manager.dirs.write() = None;
            drop(inner);
            update_psi_manager_expansion_mode(db, false);
        }
    }
}

/// The directory of the macro expansion storage.
pub fn get_base_macro_dir() -> Option<PathBuf> {
    RsPathManager::plugin_dir_in_system().map(|dir| dir.join("macros"))
}

/// [`get_base_macro_dir`], or a temporary directory if the system directory is unknown.
fn base_macro_dir() -> PathBuf {
    get_base_macro_dir()
        .unwrap_or_else(|| RsPathManager::temp_plugin_dir_in_system().join("macros"))
}

fn corruption_marker_file() -> PathBuf {
    base_macro_dir().join(CORRUPTION_MARKER_NAME)
}

/// Deletes the contents of `dir`, keeping the directory itself.
fn clean_directory(dir: &Path) -> io::Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            std::fs::remove_dir_all(entry.path())?;
        } else {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

fn delete_file_if_exists(path: &Path) {
    if let Err(error) = std::fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(target: MACRO_LOG, "Failed to delete {}: {error}", path.display());
    }
}

fn update_dirs(project_dir_name: Option<&str>) -> Dirs {
    let project_dir_name = project_dir_name
        .map(str::to_owned)
        .unwrap_or_else(|| random_lowercase_alphabetic(8));
    let base_project_dir = base_macro_dir();
    if let Err(error) = std::fs::create_dir_all(&base_project_dir) {
        tracing::warn!(
            target: MACRO_LOG,
            "Failed to create {}: {error}",
            base_project_dir.display()
        );
    }
    let data_file = base_project_dir.join(format!("{project_dir_name}.dat"));
    evict_stale_storages(
        &base_project_dir,
        &data_file,
        SystemTime::now(),
        MAX_STORAGE_AGE,
        MAX_TOTAL_STORAGE_SIZE,
    );
    Dirs {
        data_file,
        project_dir_name,
    }
}

/// Deletes the expansion storages (`<project>.dat` files in `base_dir`) of other projects
/// than the one of `current` that were not saved for `max_age`, and then the least recently
/// saved ones until all storages take at most `max_total_size` bytes, so that the storages
/// of projects that are not opened anymore do not pile up.
fn evict_stale_storages(
    base_dir: &Path,
    current: &Path,
    now: SystemTime,
    max_age: Duration,
    max_total_size: u64,
) {
    let Ok(entries) = std::fs::read_dir(base_dir) else {
        return;
    };
    let mut storages: Vec<(PathBuf, SystemTime, u64)> = entries
        .flatten()
        .filter(|entry| {
            let path = entry.path();
            path.extension().is_some_and(|it| it == "dat") && path != current
        })
        .filter_map(|entry| {
            let metadata = entry.metadata().ok()?;
            metadata.is_file().then(|| {
                (
                    entry.path(),
                    metadata.modified().unwrap_or(UNIX_EPOCH),
                    metadata.len(),
                )
            })
        })
        .collect();
    // The most recently saved first
    storages.sort_by_key(|it| std::cmp::Reverse(it.1));
    let mut total_size = std::fs::metadata(current).map_or(0, |it| it.len());
    for (path, modified, size) in storages {
        let is_stale = now.duration_since(modified).is_ok_and(|age| age > max_age);
        if is_stale || total_size + size > max_total_size {
            tracing::debug!(target: MACRO_LOG, "Deleting stale macro expansion storage {}", path.display());
            delete_file_if_exists(&path);
        } else {
            total_size += size;
        }
    }
}

fn random_lowercase_alphabetic(length: usize) -> String {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u128(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |it| it.as_nanos()),
    );
    let mut seed = hasher.finish();
    (0..length)
        .map(|_| {
            let char = char::from(b'a' + (seed % 26) as u8);
            seed /= 26;
            char
        })
        .collect()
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
        format!("/{MACRO_EXPANSION_VFS_ROOT}/{}", self.project_dir_name)
    }
}

/// The macro expansion engine once its storage is loaded.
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
    /// The [`macros_fingerprint`] of each edited file as of its last change.
    macros_fingerprints: Mutex<FxHashMap<FileId, u64>>,
    subscriptions: Mutex<Vec<SubscriptionId>>,
    settings_subscription: Mutex<Option<(Arc<RustProjectSettingsService>, SettingsListenerId)>>,
}

impl MacroExpansionServiceImplInner {
    fn new(dirs: Dirs) -> MacroExpansionServiceImplInner {
        let modification_tracker = Arc::new(AtomicModificationCounter::new());
        MacroExpansionServiceImplInner {
            expansions_dir_vi: dirs.expansion_dir_path(),
            dirs,
            last_saved_storage_mod_count: AtomicU64::new(modification_tracker.get()),
            modification_tracker,
            last_updated_macros_at: Arc::default(),
            macro_expansion_mode: RwLock::new(MacroExpansionScope::None),
            enabled_in_unit_tests: AtomicBool::new(true),
            macros_fingerprints: Mutex::new(FxHashMap::default()),
            subscriptions: Mutex::new(Vec::new()),
            settings_subscription: Mutex::new(None),
        }
    }

    /// Loads the expansion storage of `dirs` into the macro expansion file system (or creates
    /// an empty expansion directory).
    fn build(db: &RoverDb, dirs: Dirs) -> Arc<MacroExpansionServiceImplInner> {
        MacroExpansionManager::check_invalidated_storage();
        let fs = MacroExpansionFileSystem::get_instance(db);
        let expansion_dir_path = dirs.expansion_dir_path();
        create_expansion_directory(&fs, &expansion_dir_path);
        match load_storage(&dirs.data_file) {
            Some(storage) => {
                let storage = storage.with_current_crate_ids(db);
                restore_storage(db, &fs, &expansion_dir_path, &storage);
            }
            None => tracing::debug!(target: MACRO_LOG, "Using fresh ExpandedMacroStorage"),
        }
        Arc::new(MacroExpansionServiceImplInner::new(dirs))
    }

    fn is_expansion_file_of_current_project(&self, db: &RoverDb, file: FileId) -> bool {
        db.file_path(file).is_some_and(|path| {
            path.is_macro()
                && path
                    .as_str()
                    .strip_prefix(&self.expansions_dir_vi)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
    }

    fn get_crate_for_expansion_file(
        &self,
        db: &RoverDb,
        file: FileId,
    ) -> Option<(CratePersistentId, String)> {
        if !self.is_expansion_file_of_current_project(db, file) {
            return None;
        }
        crate_and_expansion_name(db.file_path(file)?.as_str())
    }

    fn save(&self, db: &RoverDb) -> io::Result<()> {
        let mod_count = self.modification_tracker.get();
        if self.last_saved_storage_mod_count.load(Ordering::Acquire) == mod_count {
            return Ok(());
        }
        let fs = MacroExpansionFileSystem::get_instance(db);
        let dir_to_save = fs
            .get_directory(&self.expansions_dir_vi)
            .unwrap_or_else(|| {
                tracing::warn!(
                    target: MACRO_LOG,
                    "Expansion directory does not exist when saving the component: {}",
                    self.expansions_dir_vi
                );
                FsDir::new(self.dirs.project_dir_name.as_str())
            });
        let storage = SavedExpansions::from_fs_dir(db, &dir_to_save, &self.expansions_dir_vi);
        // An average stdlib storage size
        let mut buffer = Vec::with_capacity(1024 * 1024);
        storage.write_to(&mut buffer)?;

        if let Some(parent) = self.dirs.data_file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&self.dirs.data_file, buffer)?;
        self.last_saved_storage_mod_count
            .store(mod_count, Ordering::Release);
        Ok(())
    }

    fn dispose(&self, db: &RoverDb) {
        self.dispose_listeners(db);
        // Can be invoked in heavy tests
        if !is_unit_test_mode() {
            self.release_expansion_directory(db);
        }
    }

    fn release_expansion_directory(&self, db: &RoverDb) {
        let fs = MacroExpansionFileSystem::get_instance(db);
        delete_expansion_directory(db, &fs, &self.expansions_dir_vi);
    }

    fn clean_macros_directory_and_storage(self: &Arc<Self>, db: &RoverDb) {
        match db_handle(db) {
            Some(handle) => task_queue(db).run(Box::new(CleanMacrosTask {
                db: handle,
                inner: self.clone(),
            })),
            None => self.clean_macros_directory(db),
        }
    }

    fn clean_macros_directory(&self, db: &RoverDb) {
        let fs = MacroExpansionFileSystem::get_instance(db);
        delete_expansion_directory(db, &fs, &self.expansions_dir_vi);
        create_expansion_directory(&fs, &self.expansions_dir_vi);
        delete_file_if_exists(&self.dirs.data_file);
        // The expansion files of all crates have to be created again
        self.last_updated_macros_at.lock().clear();
        self.modification_tracker.increment();
        db.inc_rust_structure_modification_count();
    }

    fn state_loaded(self: &Arc<Self>, db: &RoverDb) {
        if is_unit_test_mode() {
            tracing::error!(
                target: MACRO_LOG,
                "MacroExpansionManager is initialized manually in unit tests"
            );
        }
        self.setup_listeners(db);

        match db.cargo_projects() {
            Some(cargo_projects) if cargo_projects.initialized() => {
                if cargo_projects.has_at_least_one_valid_project() {
                    self.process_unprocessed_macros(db);
                    tracing::debug!(
                        target: MACRO_LOG,
                        "Loading MacroExpansionManager finished - macros are being processed"
                    );
                } else {
                    // No projects - no macros
                    self.clean_macros_directory_and_storage(db);
                    tracing::debug!(
                        target: MACRO_LOG,
                        "Loading MacroExpansionManager finished - no rust projects"
                    );
                }
            }
            // Macros are processed once Cargo projects are loaded, see `CargoProjectsChanged`
            _ => tracing::debug!(
                target: MACRO_LOG,
                "Loading MacroExpansionManager finished - no events fired"
            ),
        }
    }

    fn setup_listeners(self: &Arc<Self>, db: &RoverDb) {
        let Some(handle) = db_handle(db) else {
            tracing::warn!(
                target: MACRO_LOG,
                "No `Weak<RoverDb>` service is registered; macro changes are not tracked"
            );
            return;
        };
        let this = Arc::downgrade(self);
        let with_inner = move |f: &dyn Fn(&Arc<Self>, &RoverDb)| {
            if let (Some(inner), Some(db)) = (this.upgrade(), handle.upgrade()) {
                f(&inner, &db);
            }
        };
        let with_inner = Arc::new(with_inner);

        let psi_changed = db.events().subscribe::<RustPsiChanged>({
            let with_inner = with_inner.clone();
            move |event| with_inner(&|inner, db| inner.rust_psi_changed(db, event))
        });
        let cargo_projects_changed = db.events().subscribe::<CargoProjectsChanged>({
            let with_inner = with_inner.clone();
            move |_| with_inner(&|inner, db| inner.process_unprocessed_macros(db))
        });
        self.subscriptions
            .lock()
            .extend([psi_changed, cargo_projects_changed]);

        if let Some(settings) = db.try_service::<RustProjectSettingsService>() {
            let id = settings.subscribe(Arc::new(move |event: &dyn DynSettingsChangedEvent| {
                // Changes affecting Cargo metadata are handled on `CargoProjectsChanged`
                if event.affects_cargo_metadata() {
                    return;
                }
                let is_engine_changed = event
                    .downcast_ref::<RustProjectSettings>()
                    .is_some_and(|event| event.is_changed(|it| &it.macro_expansion_engine));
                if is_engine_changed {
                    with_inner(&|inner, db| inner.settings_changed(db));
                }
            }));
            *self.settings_subscription.lock() = Some((settings, id));
        }
    }

    fn dispose_listeners(&self, db: &RoverDb) {
        for id in self.subscriptions.lock().drain(..) {
            db.events().unsubscribe(id);
        }
        if let Some((settings, id)) = self.settings_subscription.lock().take() {
            settings.unsubscribe(id);
        }
    }

    fn settings_changed(self: &Arc<Self>, db: &RoverDb) {
        let is_expansion_mode_new = self.is_expansion_mode_new(db);
        if !is_expansion_mode_new {
            self.clean_macros_directory_and_storage(db);
        }
        update_psi_manager_expansion_mode(db, is_expansion_mode_new);
        db.def_map_service().schedule_rebuild_all_def_maps();
        db.inc_rust_structure_modification_count();
        self.process_unprocessed_macros(db);
    }

    /// A Rust file changed. Changes of macro calls are not Rust structure modifications, so
    /// any change of a file outside the expansion directory may require expanding macros;
    /// outside of unit tests, only the changes [`Self::may_change_macros`] do.
    fn rust_psi_changed(&self, db: &RoverDb, event: &RustPsiChanged) {
        if !self.is_expansion_mode_new(db) {
            return;
        }
        if MacroExpansionManager::is_expansion_file(db, event.file) {
            return;
        }
        if db
            .try_service::<RsPsiManager>()
            .is_some_and(|manager| manager.is_ignore_psi_events(event.file))
        {
            return;
        }
        let Some(file) = RsFile::from_file_id(db, event.file) else {
            return;
        };
        let def_map_service = db.def_map_service();
        def_map_service.on_file_changed(&file);
        // `DefMap`s that were never built are built on first use, nothing to bring up to date
        if !def_map_service.has_built_def_maps() {
            return;
        }
        if !is_unit_test_mode() && !self.may_change_macros(db, event) {
            return;
        }
        self.process_changed_macros(db);
    }

    /// Whether a change may affect the expansion of macros, `ChangedMacroUpdater.rustPsiChanged`:
    /// a Rust structure modification, or a change of a macro call (or definition) whose own
    /// modification tracker hides it from the Rust structure.
    fn may_change_macros(&self, db: &RoverDb, event: &RustPsiChanged) -> bool {
        let fingerprint = macros_fingerprint(db, event.file);
        let mut fingerprints = self.macros_fingerprints.lock();
        let previous = match fingerprint {
            Some(fingerprint) => fingerprints.insert(event.file, fingerprint),
            None => fingerprints.remove(&event.file),
        };
        event.is_structure_modification || fingerprint.is_none() || previous != fingerprint
    }

    fn reexpand(self: &Arc<Self>, db: &RoverDb) {
        self.clean_macros_directory_and_storage(db);
        self.process_unprocessed_macros(db);
    }

    fn expansion_mode(&self, db: &RoverDb) -> MacroExpansionMode {
        if is_unit_test_mode() {
            MacroExpansionMode::New {
                scope: *self.macro_expansion_mode.read(),
            }
        } else {
            db.try_service::<RustProjectSettingsService>()
                .map_or_else(MacroExpansionEngine::default, |settings| {
                    settings.macro_expansion_engine()
                })
                .into()
        }
    }

    fn is_expansion_mode_new(&self, db: &RoverDb) -> bool {
        matches!(self.expansion_mode(db), MacroExpansionMode::New { .. })
    }

    fn process_unprocessed_macros(&self, db: &RoverDb) {
        tracing::info!(target: MACRO_LOG, "processUnprocessedMacros");
        self.process_macros(db, TaskType::MacrosUnprocessed);
    }

    fn process_changed_macros(&self, db: &RoverDb) {
        tracing::info!(target: MACRO_LOG, "processChangedMacros");
        self.process_macros(db, TaskType::MacrosFull);
    }

    fn process_macros(&self, db: &RoverDb, task_type: TaskType) {
        if !self.is_expansion_mode_new(db) || !self.enabled_in_unit_tests.load(Ordering::Acquire) {
            return;
        }
        if is_unit_test_mode() && db.is_dumb_mode() {
            return;
        }
        let handle = db_handle(db);
        let task = MacroExpansionTask::new(
            handle.clone().unwrap_or_default(),
            self.modification_tracker.clone(),
            self.last_updated_macros_at.clone(),
            self.dirs.project_dir_name.clone(),
            task_type,
        );
        match handle {
            Some(_) => task_queue(db).run(Box::new(task)),
            // The task queue runs macro expansion tasks synchronously in unit tests, so the
            // borrowed database can be used directly.
            None if is_unit_test_mode() => {
                task.expand_macros(db);
                MacroExpansionTaskFinished::emit(db);
            }
            None => tracing::warn!(
                target: MACRO_LOG,
                "No `Weak<RoverDb>` service is registered; macros are not expanded"
            ),
        }
    }

    fn get_expansion_for(
        &self,
        db: &RoverDb,
        call: &AnyRsPossibleMacroCall,
    ) -> MacroExpansionCachedResult {
        match self.expansion_mode(db) {
            MacroExpansionMode::Disabled => {
                return MacroExpansionCachedResult::ever_changed(Err(
                    GetMacroExpansionError::MacroExpansionIsDisabled,
                ));
            }
            MacroExpansionMode::Old => {
                return match call {
                    AnyRsPossibleMacroCall::MacroCall(call) => expand_macro_old(db, call),
                    AnyRsPossibleMacroCall::MetaItem(_) => {
                        MacroExpansionCachedResult::ever_changed(Err(
                            GetMacroExpansionError::MemExpAttrMacro,
                        ))
                    }
                };
            }
            MacroExpansionMode::New { .. } => {}
        }

        let ever_changed = |error| MacroExpansionCachedResult::ever_changed(Err(error));

        let containing_rs_file = call.containing_rs_file_skipping_code_fragments(db);
        let Some(info) = call
            .containing_mod(db)
            .and_then(|mod_| get_mod_info(db, &mod_.into()))
        else {
            return ever_changed(GetMacroExpansionError::ModDataNotFound);
        };

        if let Some(file) = &containing_rs_file
            && i64::from(macro_expansion_depth(db, file))
                >= i64::from(info.def_map.recursion_limit())
        {
            MacroExpansionManagerTestmarks::TOO_DEEP_EXPANSION.hit();
            return ever_changed(GetMacroExpansionError::TooDeepExpansion);
        }

        let is_in_expansion_storage = call
            .psi()
            .file_id()
            .is_some_and(|file_id| !is_memory_expansion_file(db, file_id));
        if !call.is_top_level_expansion(db) || !is_in_expansion_storage {
            return expand_macro_to_memory_file(db, call, true);
        }

        let Some(macro_index) =
            info.get_macro_index(db, &possible_macro_call_element(call), &info.crate_)
        else {
            return ever_changed(self.get_reason_why_expansion_file_not_found(
                db,
                call,
                &info.crate_,
                &info.def_map,
                None,
            ));
        };
        let Some(expansion_file_id) =
            self.get_expansion_virtual_file(db, &info.def_map, &macro_index)
        else {
            return ever_changed(self.get_reason_why_expansion_file_not_found(
                db,
                call,
                &info.crate_,
                &info.def_map,
                Some(&macro_index),
            ));
        };

        let expansion_file = match db.file_data(expansion_file_id) {
            None => return ever_changed(GetMacroExpansionError::VirtualFileFoundButPsiIsNull),
            Some(data) if data.kind() != FileKind::Rust => {
                return ever_changed(GetMacroExpansionError::VirtualFileFoundButPsiIsUnknown);
            }
            Some(data) if data.text().len() as u64 > RUST_FILE_SIZE_LIMIT_FOR_INTELLISENSE => {
                return ever_changed(GetMacroExpansionError::TooLargeExpansion);
            }
            Some(_) => match RsFile::from_file_id(db, expansion_file_id) {
                Some(file) => file,
                None => return ever_changed(GetMacroExpansionError::VirtualFileFoundButPsiIsNull),
            },
        };

        if self
            .get_expanded_from_by_expansion_file(db, &expansion_file)
            .as_ref()
            != Some(call)
        {
            return ever_changed(GetMacroExpansionError::InconsistentExpansionExpandedFrom);
        }

        let Some(expansion) =
            get_expansion_from_expanded_file(db, MacroExpansionContext::Item, &expansion_file)
        else {
            tracing::error!(
                target: MACRO_LOG,
                "Failed to get the items of the expansion file {expansion_file_id:?}"
            );
            return ever_changed(GetMacroExpansionError::VirtualFileFoundButPsiIsUnknown);
        };
        let expansion_tree = TreeId::from_file(expansion_file_id);
        let deps = match call {
            AnyRsPossibleMacroCall::MacroCall(_) => Deps::NONE.with_tree(expansion_tree),
            AnyRsPossibleMacroCall::MetaItem(_) => {
                rust_structure_or_any_psi_modification_tracker(db, call).with_tree(expansion_tree)
            }
        };
        MacroExpansionCachedResult::new(Ok(expansion), deps)
    }

    fn get_expanded_from(
        &self,
        db: &RoverDb,
        element: &AnyRsExpandedElement,
    ) -> Option<AnyRsPossibleMacroCall> {
        let parent = RsFile::from_psi_node(element.stub_parent(db)?)?;
        self.get_expanded_from_by_expansion_file(db, &parent)
    }

    fn get_expanded_from_by_expansion_file(
        &self,
        db: &RoverDb,
        parent: &RsFile,
    ) -> Option<AnyRsPossibleMacroCall> {
        db.cached_preventing_recursion(
            CacheKey::new(GET_EXPANDED_FROM_KEY, parent.node_key()),
            Deps::PSI_ANY,
            || self.do_get_expanded_from_for_expansion_file(db, parent),
        )
        .flatten()
    }

    fn do_get_expanded_from_for_expansion_file(
        &self,
        db: &RoverDb,
        parent: &RsFile,
    ) -> Option<AnyRsPossibleMacroCall> {
        let (def_map, expansion_name) = self.get_def_map_for_expansion_file(db, parent)?;
        let call_info = def_map
            .expansion_name_to_macro_call
            .read()
            .get(expansion_name.as_str())
            .cloned()?;
        let crate_ = db.crate_graph().find_crate_by_id(db, def_map.crate_)?;
        let info = RsModInfo::new(def_map, call_info.containing_mod, crate_, None);
        self.find_macro_call_by_macro_index(db, &info, &call_info.macro_index, call_info.kind)
    }

    fn get_included_from(&self, db: &RoverDb, file: &RsFile) -> Option<PsiNode<RsMacroCall>> {
        db.cached_preventing_recursion(
            CacheKey::new(GET_INCLUDED_FROM_KEY, file.node_key()),
            Deps::PSI_ANY,
            || self.do_get_included_from(db, file),
        )
        .flatten()
    }

    fn do_get_included_from(&self, db: &RoverDb, file: &RsFile) -> Option<PsiNode<RsMacroCall>> {
        let crate_ = file.containing_crate(db);
        let crate_id = crate_.id()?;
        let inclusion_point = find_file_inclusion_points_for(db, file)
            .into_iter()
            .find(|it| it.def_map.crate_ == crate_id)?;
        let include_macro_index = inclusion_point.include_macro_index?;
        let info = RsModInfo::new(
            inclusion_point.def_map,
            inclusion_point.mod_data,
            crate_,
            None,
        );
        self.find_macro_call_by_macro_index(
            db,
            &info,
            &include_macro_index,
            RsProcMacroKind::FunctionLike,
        )?
        .cast::<PsiNode<RsMacroCall>>()
    }

    fn get_context_of_macro_call_expanded_from(
        &self,
        db: &RoverDb,
        stub_parent: &RsFile,
    ) -> Option<AnyRsElement> {
        db.cached_preventing_recursion(
            CacheKey::new(
                GET_CONTEXT_OF_MACRO_CALL_EXPANDED_FROM_KEY,
                stub_parent.node_key(),
            ),
            Deps::PSI_ANY,
            || self.do_get_context_of_macro_call_expanded_from(db, stub_parent),
        )
        .flatten()
    }

    fn do_get_context_of_macro_call_expanded_from(
        &self,
        db: &RoverDb,
        stub_parent: &RsFile,
    ) -> Option<AnyRsElement> {
        let (def_map, expansion_name) = self.get_def_map_for_expansion_file(db, stub_parent)?;
        let call_info = def_map
            .expansion_name_to_macro_call
            .read()
            .get(expansion_name.as_str())
            .cloned()?;
        single(call_info.containing_mod.to_rs_mod(db)).map(AnyRsElement::from)
    }

    fn find_macro_call_by_macro_index(
        &self,
        db: &RoverDb,
        info: &RsModInfo,
        macro_index: &MacroIndex,
        kind: RsProcMacroKind,
    ) -> Option<AnyRsPossibleMacroCall> {
        let owner_index = if kind == RsProcMacroKind::Derive {
            parent_macro_index(macro_index)?
        } else {
            macro_index.clone()
        };

        let scope = self.find_scope(db, info, &owner_index)?;
        let owner = scope
            .psi()
            .find_item_with_macro_index(db, owner_index.last())?;
        if kind == RsProcMacroKind::FunctionLike {
            owner
                .cast::<RsMacroCall>()
                .map(AnyRsPossibleMacroCall::from)
        } else {
            let owner = AnyRsAttrProcMacroOwner::from_psi_node(owner)?;
            find_attr_or_derive_macro_call(
                db,
                &owner,
                macro_index.last(),
                kind == RsProcMacroKind::Derive,
                &info.crate_,
            )
        }
    }

    fn find_scope(
        &self,
        db: &RoverDb,
        info: &RsModInfo,
        owner_index: &MacroIndex,
    ) -> Option<AnyRsMod> {
        let mut nested_indices = Vec::new();
        let mod_index = &info.mod_data.macro_index;
        let mut parent_index = owner_index.clone();
        let nearest_known_parent = loop {
            parent_index = parent_macro_index(&parent_index)?;
            if &parent_index == mod_index {
                break single(info.mod_data.to_rs_mod_rs_mod_info(db, info))?;
            }
            if info
                .def_map
                .macro_call_to_expansion_name
                .read()
                .contains_key(&parent_index)
            {
                break AnyRsMod::from(self.get_expansion_psi_file(
                    db,
                    &info.def_map,
                    &parent_index,
                )?);
            }
            nested_indices.push(parent_index.last());
        };

        let mut parent = nearest_known_parent;
        for macro_index_in_parent in nested_indices.into_iter().rev() {
            let macro_call = parent
                .psi()
                .find_item_with_macro_index(db, macro_index_in_parent)?
                .cast::<RsMacroCall>()?;
            parent = AnyRsMod::from(macro_call.find_including_file(db)?);
        }
        Some(parent)
    }

    fn get_expansion_psi_file(
        &self,
        db: &RoverDb,
        def_map: &CrateDefMap,
        call_index: &MacroIndex,
    ) -> Option<RsFile> {
        RsFile::from_file_id(
            db,
            self.get_expansion_virtual_file(db, def_map, call_index)?,
        )
    }

    fn get_expansion_virtual_file(
        &self,
        db: &RoverDb,
        def_map: &CrateDefMap,
        call_index: &MacroIndex,
    ) -> Option<FileId> {
        let expansion_name = def_map
            .macro_call_to_expansion_name
            .read()
            .get(call_index)?
            .clone();
        // "/rust_expanded_macros/<project_id>/<crate_id>/<m>/<i>/<mix_hash>_<order>.rs"
        let expansion_path = format!(
            "{}/{}/{}",
            self.expansions_dir_vi,
            def_map.crate_.0,
            expansion_name_to_path(&expansion_name)
        );
        let file = db.macro_overlay().file_id(db.vfs(), &expansion_path)?;
        test_assert(|| {
            db.file_data(file)
                .is_some_and(|data| data.kind() == FileKind::Rust)
        });
        Some(file)
    }

    fn get_reason_why_expansion_file_not_found(
        &self,
        db: &RoverDb,
        call: &AnyRsPossibleMacroCall,
        crate_: &CrateRef,
        def_map: &CrateDefMap,
        call_index: Option<&MacroIndex>,
    ) -> GetMacroExpansionError {
        if !call.exists_after_expansion_with_crate(db, Some(crate_)) {
            return GetMacroExpansionError::CfgDisabled;
        }

        let resolve_result = call.resolve_to_macro_without_psi_with_err(db, true);

        let is_proc_macro = match &resolve_result {
            Ok(def) => matches!(def.data, RsMacroData::Proc(_)),
            Err(error) => *error == ResolveMacroWithoutPsiError::NoProcMacroArtifact,
        };

        let proc_macro_experimental_feature = match call.possible_macro_call_kind() {
            RsPossibleMacroCallKind::MacroCall(_) => RsExperiments::FN_LIKE_PROC_MACROS,
            RsPossibleMacroCallKind::MetaItem(meta) => {
                if RsProcMacroPsiUtil::can_be_custom_derive(db, &meta) {
                    RsExperiments::DERIVE_PROC_MACROS
                } else {
                    RsExperiments::ATTR_PROC_MACROS
                }
            }
        };

        let proc_macro_expansion_is_disabled = is_proc_macro
            && !ProcMacroApplicationService::is_kind_enabled(proc_macro_experimental_feature);
        if proc_macro_expansion_is_disabled {
            return GetMacroExpansionError::ExpansionError(MacroExpansionError::Proc(
                ProcMacroExpansionError::ProcMacroExpansionIsDisabled,
            ));
        }

        if let Err(error) = resolve_result {
            return error.to_expansion_error();
        }

        let Some(call_index) = call_index else {
            return GetMacroExpansionError::NoMacroIndex;
        };
        let Some(expansion_name) = def_map
            .macro_call_to_expansion_name
            .read()
            .get(call_index)
            .cloned()
        else {
            return GetMacroExpansionError::ExpansionNameNotFound;
        };
        // A generic error if we don't know the exact error
        let Some(cached) = extract_mix_hash_from_expansion_name(&expansion_name)
            .and_then(|mix_hash| cached_expansion_error(db, mix_hash))
        else {
            return GetMacroExpansionError::ExpansionFileNotFound;
        };
        match cached {
            Some(error) => GetMacroExpansionError::ExpansionError(error),
            None => GetMacroExpansionError::InconsistentExpansionCacheAndVfs,
        }
    }

    fn get_def_map_for_expansion_file(
        &self,
        db: &RoverDb,
        file: &RsFile,
    ) -> Option<(Arc<CrateDefMap>, String)> {
        let (crate_id, expansion_name) = self.get_crate_for_expansion_file(db, file.file_id()?)?;
        let def_map = db.def_map_service().get_or_update_if_needed(db, crate_id)?;
        Some((def_map, expansion_name))
    }

    fn dispose_unit_test(
        &self,
        db: &RoverDb,
        save_cache_on_dispose: bool,
        clear_cache_before_dispose: bool,
    ) {
        if !is_unit_test_mode() {
            tracing::error!(target: MACRO_LOG, "Unit test disposal outside of unit tests");
        }

        let task_queue = task_queue(db);
        task_queue.cancel_tasks(TaskType::MacrosClear);
        while !task_queue.wait_until_empty(Duration::from_millis(10)) {}

        self.dispose_listeners(db);

        if clear_cache_before_dispose {
            let fs = MacroExpansionFileSystem::get_instance(db);
            delete_expansion_directory(db, &fs, &self.expansions_dir_vi);
            create_expansion_directory(&fs, &self.expansions_dir_vi);
        }

        if save_cache_on_dispose {
            if let Err(error) = self.save(db) {
                tracing::warn!(target: MACRO_LOG, "Failed to save macro expansions: {error}");
            }
        } else {
            delete_file_if_exists(&self.dirs.data_file);
        }

        self.release_expansion_directory(db);
    }
}

/// Deletes all expansion files and the expansion storage of the project.
struct CleanMacrosTask {
    db: Weak<RoverDb>,
    inner: Arc<MacroExpansionServiceImplInner>,
}

impl RsTask for CleanMacrosTask {
    fn title(&self) -> String {
        RsBundle::message("progress.title.cleaning.outdated.macros", &[])
    }

    fn task_type(&self) -> TaskType {
        TaskType::MacrosClear
    }

    fn run_sync_in_unit_tests(&self) -> bool {
        true
    }

    fn run(&mut self, _indicator: &CancellationToken) {
        if let Some(db) = self.db.upgrade() {
            self.inner.clean_macros_directory(&db);
        }
    }
}

/// The handle of `db` that background tasks and listeners keep: a registered `Weak<RoverDb>`
/// service.
fn db_handle(db: &RoverDb) -> Option<Weak<RoverDb>> {
    db.try_service::<Weak<RoverDb>>()
        .map(|handle| Weak::clone(&handle))
}

/// The queue of Cargo and macro expansion tasks of the project.
fn task_queue(db: &RoverDb) -> Arc<RsProjectTaskQueueService> {
    db.service_or_register(|| Arc::new(RsProjectTaskQueueService::default()))
}

fn update_psi_manager_expansion_mode(db: &RoverDb, is_expansion_mode_new: bool) {
    if let Some(manager) = db.try_service::<RsPsiManager>() {
        manager.set_macro_expansion_mode_new(is_expansion_mode_new);
    }
}

fn create_expansion_directory(fs: &MacroExpansionFileSystem, path: &str) {
    for dir in [format!("/{MACRO_EXPANSION_VFS_ROOT}"), path.to_owned()] {
        if let Err(error) = fs.create_directory_if_not_exists(&dir) {
            tracing::warn!(target: MACRO_LOG, "{error}");
        }
    }
}

/// Deletes the directory at `path` with all its expansion files from the database.
fn delete_expansion_directory(db: &RoverDb, fs: &MacroExpansionFileSystem, path: &str) {
    let Some(dir) = fs.get_directory(path) else {
        return;
    };
    if !has_files(&dir) {
        if let Err(error) = fs.delete_file(path) {
            tracing::warn!(target: MACRO_LOG, "{error}");
        }
        return;
    }
    let mut batch = MacroExpansionVfsBatch::new(fs, path);
    batch.delete_file(path);
    if let Err(error) = batch.apply_to_db(db) {
        tracing::warn!(target: MACRO_LOG, "Failed to delete macro expansions: {error}");
    }
}

fn has_files(dir: &FsDir) -> bool {
    dir.children().any(|child| match child {
        FsItem::Dir(dir) => has_files(dir),
        FsItem::File(_) => true,
    })
}

/// `"/rust_expanded_macros/<project_id>/<crate_id>/<m>/<i>/<name>"` → `(<crate_id>, <name>)`
fn crate_and_expansion_name(path: &str) -> Option<(CratePersistentId, String)> {
    let segments: Vec<&str> = path.split('/').filter(|it| !it.is_empty()).collect();
    let expansion_name = *segments.last()?;
    let crate_dir = segments[segments.len().checked_sub(4)?];
    let crate_id = crate_dir.parse::<u32>().ok()?;
    Some((CratePersistentId(crate_id), expansion_name.to_owned()))
}

/// A hash of the parts of `file` whose changes are not Rust structure modifications but may
/// change macro expansions: the texts of item-level macro calls and macro definitions, and of
/// the items that may be procedural macro calls. Function bodies are skipped otherwise.
///
/// `None` if the file is not parsed: it is not worth parsing just for this.
fn macros_fingerprint(db: &RoverDb, file: FileId) -> Option<u64> {
    /// `in_proc_macro_call` tells whether `node` or one of its ancestors may be a procedural
    /// macro call, if procedural macros are enabled.
    fn visit(
        db: &RoverDb,
        node: &SyntaxNode,
        text: &str,
        in_proc_macro_call: Option<bool>,
        hasher: &mut DefaultHasher,
    ) -> Option<()> {
        for child in node.children() {
            let kind = SyntaxKind::from_raw(child.kind());
            let hash_whole = match kind {
                Some(SyntaxKind::MACRO_CALL | SyntaxKind::MACRO | SyntaxKind::MACRO_2) => true,
                _ => in_proc_macro_call.is_some_and(|in_call| {
                    AnyRsAttrProcMacroOwner::can_cast(child.kind())
                        && (in_call
                            || RsProcMacroPsiUtil::may_be_proc_macro_call(db, child.clone()))
                }),
            };
            if hash_whole {
                child.kind().hash(hasher);
                text.get(Range::from(child.text_range()))?.hash(hasher);
            } else if kind != Some(SyntaxKind::FUNCTION) {
                visit(db, &child, text, in_proc_macro_call, hasher)?;
            }
        }
        Some(())
    }

    if !db.is_ast_loaded(file) {
        return None;
    }
    let root = db.rust_syntax(file)?;
    let text = db.file_text(file)?;
    let mut hasher = DefaultHasher::new();
    let in_proc_macro_call = ProcMacroApplicationService::is_any_enabled().then(|| {
        RsProcMacroPsiUtil::can_be_in_proc_macro_call_body(db, &SyntaxElement::Node(root.clone()))
    });
    visit(db, &root, &text, in_proc_macro_call, &mut hasher)?;
    Some(hasher.finish())
}

fn parent_macro_index(index: &MacroIndex) -> Option<MacroIndex> {
    (!index.indices.is_empty()).then(|| index.parent())
}

fn single<T>(items: Vec<T>) -> Option<T> {
    let mut items = items.into_iter();
    let item = items.next()?;
    items.next().is_none().then_some(item)
}

fn possible_macro_call_element(call: &AnyRsPossibleMacroCall) -> AnyRsElement {
    match call {
        AnyRsPossibleMacroCall::MacroCall(call) => call.clone().into(),
        AnyRsPossibleMacroCall::MetaItem(meta) => meta.clone().into(),
    }
}

/// The attribute macro call (`is_derive == false`) or the derive macro call with the index
/// `macro_index_in_parent` among the derives of `owner`.
fn find_attr_or_derive_macro_call(
    db: &RoverDb,
    owner: &AnyRsAttrProcMacroOwner,
    macro_index_in_parent: i32,
    is_derive: bool,
    crate_: &CrateRef,
) -> Option<AnyRsPossibleMacroCall> {
    let stub = owner.attribute_stub(db);
    let attribute_stub = stub
        .as_ref()
        .and_then(|stub| stub.payload::<RsStubPayload>())
        .and_then(RsStubPayload::as_attribute_owner);
    let attrs = ProcMacroAttribute::get_proc_macro_attribute_without_resolve(
        db,
        &AttrProcMacroOwnerPsi(owner),
        attribute_stub,
        Some(crate_.as_ref()),
        true,
        None,
        false,
    );
    for attr in attrs {
        match attr {
            ProcMacroAttribute::Attr { attr, .. } => {
                if !is_derive {
                    return Some(attr.into());
                }
            }
            ProcMacroAttribute::Derive { derives } => {
                if is_derive {
                    let index = usize::try_from(macro_index_in_parent).ok()?;
                    return derives
                        .into_iter()
                        .nth(index)
                        .map(AnyRsPossibleMacroCall::from);
                }
            }
        }
    }
    None
}

/// The PSI side of an attribute procedural macro owner.
struct AttrProcMacroOwnerPsi<'a>(&'a AnyRsAttrProcMacroOwner);

impl RsAttributeOwnerPsiOrStub<PsiNode<RsMetaItem>> for AttrProcMacroOwnerPsi<'_> {
    fn raw_meta_items(&self, db: &RoverDb) -> impl Iterator<Item = PsiNode<RsMetaItem>> {
        RsDocAndAttributeOwner::raw_meta_items(self.0, db).into_iter()
    }

    fn raw_outer_meta_items(&self, db: &RoverDb) -> impl Iterator<Item = PsiNode<RsMetaItem>> {
        RsDocAndAttributeOwner::raw_outer_meta_items(self.0, db).into_iter()
    }

    fn containing_crate(&self, db: &RoverDb) -> CrateRef {
        RsElementExt::containing_crate(self.0, db)
    }
}

impl RsAttrProcMacroOwnerPsiOrStub<PsiNode<RsMetaItem>> for AttrProcMacroOwnerPsi<'_> {}

/// Looks up expansions in the [`MacroExpansionSharedCache`] of the error type `E`. The lookup
/// is only possible for error types with an [`ExpansionErrorCachePolicy`]; for other types
/// nothing is known to be cached.
struct SharedCacheLookup<E>(PhantomData<E>);

#[allow(dead_code)]
trait CachedExpansionLookup<E> {
    /// `Some(error)` of a cached expansion, `None` if the expansion is not cached.
    fn cached_expansion_error(&self, db: &RoverDb, mix_hash: HashCode) -> Option<Option<E>>;
}

impl<E> CachedExpansionLookup<E> for &SharedCacheLookup<E>
where
    E: ExpansionErrorCachePolicy + Clone + Send + Sync + 'static,
{
    fn cached_expansion_error(&self, db: &RoverDb, mix_hash: HashCode) -> Option<Option<E>> {
        MacroExpansionSharedCache::<E>::get_instance(db)
            .get_expansion_if_cached(mix_hash)
            .map(Result::err)
    }
}

#[allow(dead_code)]
trait UncachedExpansionLookup<E> {
    fn cached_expansion_error(&self, _db: &RoverDb, _mix_hash: HashCode) -> Option<Option<E>> {
        None
    }
}

impl<E> UncachedExpansionLookup<E> for SharedCacheLookup<E> {}

/// The error of the cached expansion with `mix_hash`, `None` if the expansion is not cached.
#[allow(clippy::needless_borrow)]
fn cached_expansion_error(db: &RoverDb, mix_hash: HashCode) -> Option<Option<MacroExpansionError>> {
    (&&SharedCacheLookup::<MacroExpansionError>(PhantomData)).cached_expansion_error(db, mix_hash)
}

/// The persisted project expansion directory: the file tree with the contents and the range
/// maps of the expansion files.
#[derive(Debug, Clone, PartialEq, Eq)]
enum StoredItem {
    Dir {
        name: String,
        timestamp: u64,
        children: Vec<StoredItem>,
    },
    File {
        name: String,
        timestamp: u64,
        length: u32,
        content: Option<String>,
        range_map: Option<RangeMap>,
    },
}

impl StoredItem {
    /// The directory `dir` at `path`, with the file contents taken from `db`.
    fn from_fs_dir(db: &RoverDb, dir: &FsDir, path: &str) -> StoredItem {
        StoredItem::Dir {
            name: dir.name.to_string(),
            timestamp: dir.timestamp,
            children: dir
                .children()
                .map(|child| {
                    let child_path = format!("{path}/{}", child.name());
                    match child {
                        FsItem::Dir(dir) => StoredItem::from_fs_dir(db, dir, &child_path),
                        FsItem::File(file) => {
                            let content = db
                                .macro_overlay()
                                .file_id(db.vfs(), &child_path)
                                .and_then(|file_id| db.file_text(file_id))
                                .filter(|text| text.len() == file.length as usize)
                                .map(|text| text.to_string());
                            StoredItem::File {
                                name: file.name.to_string(),
                                timestamp: file.timestamp,
                                length: file.length,
                                content,
                                range_map: file.range_map.as_deref().cloned(),
                            }
                        }
                    }
                })
                .collect(),
        }
    }

    fn write_to(&self, out: &mut impl Write) -> io::Result<()> {
        match self {
            StoredItem::Dir {
                name,
                timestamp,
                children,
            } => {
                write_header(out, true, name, *timestamp)?;
                out.write_all(&(children.len() as u32).to_be_bytes())?;
                for child in children {
                    child.write_to(out)?;
                }
            }
            StoredItem::File {
                name,
                timestamp,
                length,
                content,
                range_map,
            } => {
                write_header(out, false, name, *timestamp)?;
                out.write_all(&length.to_be_bytes())?;
                out.write_all(&[u8::from(content.is_some())])?;
                if let Some(content) = content {
                    out.write_all(content.as_bytes())?;
                }
                out.write_all(&[u8::from(range_map.is_some())])?;
                if let Some(range_map) = range_map {
                    range_map.write_to(out)?;
                }
            }
        }
        Ok(())
    }

    fn read_from(input: &mut impl Read) -> io::Result<StoredItem> {
        let is_dir = read_bool(input)?;
        let name = read_string(input)?;
        let timestamp = u64::from_be_bytes(read_array(input)?);
        if is_dir {
            let count = u32::from_be_bytes(read_array(input)?);
            let children = (0..count)
                .map(|_| StoredItem::read_from(input))
                .collect::<io::Result<Vec<_>>>()?;
            Ok(StoredItem::Dir {
                name,
                timestamp,
                children,
            })
        } else {
            let length = u32::from_be_bytes(read_array(input)?);
            let content = if read_bool(input)? {
                let bytes = read_bytes(input, length)?;
                Some(String::from_utf8(bytes).map_err(invalid_data)?)
            } else {
                None
            };
            let range_map = if read_bool(input)? {
                Some(RangeMap::read_from(input)?)
            } else {
                None
            };
            Ok(StoredItem::File {
                name,
                timestamp,
                length,
                content,
                range_map,
            })
        }
    }

    /// Calls `f` with the path relative to `parent`, the content and the range map of every
    /// file with a content.
    fn for_each_file(&self, parent: &str, f: &mut impl FnMut(&str, &str, Option<&RangeMap>)) {
        match self {
            StoredItem::Dir { name, children, .. } => {
                let path = join_path(parent, name);
                for child in children {
                    child.for_each_file(&path, f);
                }
            }
            StoredItem::File {
                name,
                content: Some(content),
                range_map,
                ..
            } => f(&join_path(parent, name), content, range_map.as_ref()),
            StoredItem::File { content: None, .. } => {}
        }
    }
}

fn join_path(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    }
}

fn write_header(out: &mut impl Write, is_dir: bool, name: &str, timestamp: u64) -> io::Result<()> {
    out.write_all(&[u8::from(is_dir)])?;
    write_string(out, name)?;
    out.write_all(&timestamp.to_be_bytes())
}

fn read_array<const N: usize>(input: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn read_bool(input: &mut impl Read) -> io::Result<bool> {
    match read_array::<1>(input)? {
        [0] => Ok(false),
        [1] => Ok(true),
        [value] => Err(invalid_data(format!("invalid boolean {value}"))),
    }
}

fn read_bytes(input: &mut impl Read, length: u32) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input
        .by_ref()
        .take(u64::from(length))
        .read_to_end(&mut bytes)?;
    if bytes.len() != length as usize {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(bytes)
}

fn read_string(input: &mut impl Read) -> io::Result<String> {
    let length = u32::from_be_bytes(read_array(input)?);
    String::from_utf8(read_bytes(input, length)?).map_err(invalid_data)
}

/// The saved expansion directory of a project together with the root files of its crates.
///
/// The expansion files of a crate are stored in a directory named by its [`CratePersistentId`],
/// the [`FileId`] of its root module. File ids are only stable within a database, so the crate
/// directories are renamed by their root files when the expansions are loaded again.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SavedExpansions {
    dir: StoredItem,
    /// The names of the crate directories and the urls of the root files of the crates.
    crate_roots: Vec<(String, String)>,
}

impl SavedExpansions {
    fn from_fs_dir(db: &RoverDb, dir: &FsDir, path: &str) -> SavedExpansions {
        let crate_roots = dir
            .children()
            .filter_map(FsItem::as_dir)
            .filter_map(|crate_dir| {
                let crate_id = crate_dir.name.parse::<u32>().ok()?;
                let root = db.vfs().path(FileId(crate_id))?;
                Some((crate_dir.name.to_string(), root.url()))
            })
            .collect();
        SavedExpansions {
            dir: StoredItem::from_fs_dir(db, dir, path),
            crate_roots,
        }
    }

    /// The saved expansion directory with the crate directories renamed to the current ids of
    /// the crates. Directories of crates without a known root file are dropped.
    fn with_current_crate_ids(self, db: &RoverDb) -> StoredItem {
        let StoredItem::Dir {
            name,
            timestamp,
            children,
        } = self.dir
        else {
            return self.dir;
        };
        let crate_roots: FxHashMap<String, String> = self.crate_roots.into_iter().collect();
        let children = children
            .into_iter()
            .filter_map(|child| match child {
                StoredItem::Dir {
                    name,
                    timestamp,
                    children,
                } => {
                    let root = VfsPath::parse(crate_roots.get(&name)?);
                    Some(StoredItem::Dir {
                        name: db.vfs().intern(&root).raw().to_string(),
                        timestamp,
                        children,
                    })
                }
                StoredItem::File { .. } => None,
            })
            .collect();
        StoredItem::Dir {
            name,
            timestamp,
            children,
        }
    }

    fn write_to(&self, out: &mut impl Write) -> io::Result<()> {
        self.dir.write_to(out)?;
        out.write_all(&(self.crate_roots.len() as u32).to_be_bytes())?;
        for (crate_dir, root) in &self.crate_roots {
            write_string(out, crate_dir)?;
            write_string(out, root)?;
        }
        Ok(())
    }

    fn read_from(input: &mut impl Read) -> io::Result<SavedExpansions> {
        let dir = StoredItem::read_from(input)?;
        let count = u32::from_be_bytes(read_array(input)?);
        let crate_roots = (0..count)
            .map(|_| Ok((read_string(input)?, read_string(input)?)))
            .collect::<io::Result<Vec<_>>>()?;
        Ok(SavedExpansions { dir, crate_roots })
    }
}

fn write_string(out: &mut impl Write, string: &str) -> io::Result<()> {
    out.write_all(&(string.len() as u32).to_be_bytes())?;
    out.write_all(string.as_bytes())
}

fn load_storage(data_file: &Path) -> Option<SavedExpansions> {
    let bytes = match std::fs::read(data_file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::warn!(target: MACRO_LOG, "{error}");
            return None;
        }
    };
    match SavedExpansions::read_from(&mut bytes.as_slice()) {
        Ok(
            storage @ SavedExpansions {
                dir: StoredItem::Dir { .. },
                ..
            },
        ) => Some(storage),
        Ok(_) => None,
        Err(error) => {
            tracing::warn!(target: MACRO_LOG, "{error}");
            None
        }
    }
}

/// Writes the files of the loaded `storage` to the expansion directory `content_root`.
fn restore_storage(
    db: &RoverDb,
    fs: &MacroExpansionFileSystem,
    content_root: &str,
    storage: &StoredItem,
) {
    let StoredItem::Dir { children, .. } = storage else {
        return;
    };
    let mut batch = MacroExpansionVfsBatch::new(fs, content_root);
    for child in children {
        child.for_each_file("", &mut |path, content, range_map| {
            batch.create_file(path, content, range_map.cloned());
        });
    }
    if let Err(error) = batch.apply_to_db(db) {
        tracing::warn!(target: MACRO_LOG, "Failed to load macro expansions: {error}");
        return;
    }
    restore_timestamps(fs, content_root, storage);
}

/// Gives the loaded files and directories of `item` at `path` their saved timestamps.
fn restore_timestamps(fs: &MacroExpansionFileSystem, path: &str, item: &StoredItem) {
    let timestamp = match item {
        StoredItem::Dir {
            timestamp,
            children,
            ..
        } => {
            for child in children {
                let (StoredItem::Dir { name, .. } | StoredItem::File { name, .. }) = child;
                restore_timestamps(fs, &format!("{path}/{name}"), child);
            }
            *timestamp
        }
        StoredItem::File { timestamp, .. } => *timestamp,
    };
    // Files saved without a content are not loaded
    if fs.exists(path)
        && let Err(error) = fs.set_timestamp(path, timestamp)
    {
        tracing::warn!(target: MACRO_LOG, "Failed to restore the timestamp of {path}: {error}");
    }
}

/// Whether `file` is included into its crate by an `include!` macro call.
fn is_included_by_include_macro(db: &RoverDb, file: &RsFile) -> bool {
    db.cached_preventing_recursion(
        CacheKey::new(IS_INCLUDED_BY_INCLUDE_MACRO_KEY, file.node_key()),
        rust_structure_or_any_psi_modification_tracker(db, file),
        || {
            pick_single_inclusion_point(&find_file_inclusion_points_for(db, file))
                .is_some_and(|point| point.include_macro_index.is_some())
        },
    )
    .unwrap_or(false)
}

/// Whether `call` is an `include!` macro call including `file` other than the one `file` is
/// resolved in (see [`MacroExpansionManager::get_included_from`]). The items of a file
/// included into several modules are visible in each of them.
fn is_additional_include_site(db: &RoverDb, file: &RsFile, call: &PsiNode<RsMacroCall>) -> bool {
    let Some(file_id) = file.file_id() else {
        return false;
    };
    let Some(info) = call
        .containing_mod(db)
        .and_then(|mod_| get_mod_info(db, &mod_.into()))
    else {
        return false;
    };
    let Some(macro_index) =
        info.get_macro_index(db, &AnyRsElement::MacroCall(call.clone()), &info.crate_)
    else {
        return false;
    };
    info.def_map
        .file_infos
        .read()
        .get(&file_id)
        .is_some_and(|file_info| file_info.all_include_macro_indices.contains(&macro_index))
}

/// The only inclusion point, or the inclusion point of the crate with the least id.
fn pick_single_inclusion_point(points: &[FileInclusionPoint]) -> Option<&FileInclusionPoint> {
    points.iter().min_by_key(|point| point.mod_data.crate_)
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
        if projects.is_empty() {
            return;
        }
        let Some(db) = self.db.upgrade() else {
            return;
        };
        db.service_or_register(|| Arc::new(self.db.clone()));
        let manager = macro_expansion_manager(&db);
        if manager.dirs.read().is_none() && !manager.is_disposed.load(Ordering::Acquire) {
            manager.no_state_loaded(&db);
            // The projects are published before the Cargo service is marked as initialized,
            // so the loaded engine does not process macros on its own
            if let Some(inner) = manager.inner()
                && db
                    .cargo_projects()
                    .is_some_and(|cargo_projects| !cargo_projects.initialized())
            {
                inner.process_unprocessed_macros(&db);
            }
        }
    }
}

pub trait MacroExpansionManagerExt {
    /// Records that the element is expanded from `call`, for in-memory expansions.
    fn set_expanded_from(&self, db: &RoverDb, call: &AnyRsPossibleMacroCall);
}

impl<T: RsExpandedElement + ?Sized> MacroExpansionManagerExt for T {
    fn set_expanded_from(&self, db: &RoverDb, call: &AnyRsPossibleMacroCall) {
        let psi = self.psi();
        psi.syntax(db)
            .tree_root()
            .user_data()
            .get_or_insert_with(&RS_EXPANSION_MACRO_CALL, Mutex::default)
            .lock()
            .insert(psi.ptr(), call.clone());
    }
}

/// The macro call `element` of an in-memory expansion is expanded from, see
/// [`MacroExpansionManagerExt::set_expanded_from`].
fn in_memory_expanded_from(
    db: &RoverDb,
    element: &AnyRsExpandedElement,
) -> Option<AnyRsPossibleMacroCall> {
    let psi = element.psi();
    let syntax = match psi.as_ast() {
        Some(node) => node.syntax().clone(),
        None if db.is_ast_loaded(psi.file_id()?) => psi.try_syntax(db)?,
        None => return None,
    };
    let calls = syntax
        .tree_root()
        .user_data()
        .get(&RS_EXPANSION_MACRO_CALL)?;
    calls.lock().get(&psi.ptr()).cloned()
}

fn expand_macro_old(db: &RoverDb, call: &PsiNode<RsMacroCall>) -> MacroExpansionCachedResult {
    let call = AnyRsPossibleMacroCall::from(call.clone());
    // Most of std macros contain the only `impl`s which are not supported for now, so ignoring them
    if call.containing_crate(db).origin() == PackageOrigin::Stdlib {
        return mem_expansion_result(db, &call, Err(GetMacroExpansionError::OldEngineStd));
    }
    // Old macros already consume too much memory, don't force them to consume more by range maps
    expand_macro_to_memory_file(db, &call, is_unit_test_mode())
}

fn expand_macro_to_memory_file(
    db: &RoverDb,
    call: &AnyRsPossibleMacroCall,
    store_range_map: bool,
) -> MacroExpansionCachedResult {
    let deps = mem_expansion_deps(db, call);
    // Only one expansion file per macro call exists while the call is unchanged
    let MemExpansionResult(result) = db.cached_relocatable(
        CacheKey::new(RS_EXPANSION_RESULT, call.node_key()),
        deps,
        || MemExpansionResult(do_expand_macro_to_memory_file(db, call, store_range_map)),
    );
    // An expansion moved along with its call by an edit of the file is still bound to the
    // call and its context as they were before the edit
    if let Ok(expansion) = &result
        && expansion.file.file_id().is_none()
        && !is_bound_to(db, expansion, call)
    {
        bind_memory_expansion(db, call, expansion);
    }
    MacroExpansionCachedResult::new(result, deps)
}

/// The result of an in-memory expansion. It stays valid while its call is untouched by the
/// changes of its file that are not Rust structure modifications, except for item expansions,
/// whose files belong to the call they were created for.
#[derive(Clone)]
struct MemExpansionResult(Result<MacroExpansion, GetMacroExpansionError>);

impl Relocate for MemExpansionResult {
    fn relocate(&self, _relocation: &TreeRelocation) -> Option<MemExpansionResult> {
        match &self.0 {
            Ok(expansion) if expansion.file.file_id().is_some() => None,
            _ => Some(self.clone()),
        }
    }
}

/// Whether the elements of `expansion` are linked to `call` and its context, see
/// [`bind_memory_expansion`].
fn is_bound_to(db: &RoverDb, expansion: &MacroExpansion, call: &AnyRsPossibleMacroCall) -> bool {
    let Some(element) = expansion.elements().into_iter().next() else {
        return true;
    };
    in_memory_expanded_from(db, &element).as_ref() == Some(call)
        && element.context(db) == call.context_to_set_for_expansion(db)
}

fn do_expand_macro_to_memory_file(
    db: &RoverDb,
    call: &AnyRsPossibleMacroCall,
    store_range_map: bool,
) -> Result<MacroExpansion, GetMacroExpansionError> {
    let def = call
        .resolve_to_macro_without_psi_with_err(db, false)
        .map_err(|error| error.to_expansion_error())?;
    let crate_ = call.containing_crate(db);
    if crate_.is_fake() {
        return Err(GetMacroExpansionError::Unresolved);
    }
    if !call.is_enabled_by_cfg_with_crate(db, &crate_) {
        return Err(GetMacroExpansionError::CfgDisabled);
    }
    let expand = || {
        let expansion = FunctionLikeMacroExpander::for_crate(db, &crate_)
            .expand_macro(db, &def, call, store_range_map, true)
            .map_err(|error| match error {
                MacroExpansionAndParsingError::MacroCallSyntaxError => {
                    GetMacroExpansionError::MacroCallSyntax
                }
                MacroExpansionAndParsingError::ParsingError {
                    expansion_text,
                    context,
                } => GetMacroExpansionError::MemExpParsingError {
                    expansion_text,
                    context,
                },
                MacroExpansionAndParsingError::ExpansionError(error) => {
                    GetMacroExpansionError::ExpansionError(error)
                }
            })?;
        let is_in_file = expansion
            .file
            .file_id()
            .is_some_and(|file_id| is_memory_expansion_file(db, file_id));
        // The call and the context are known to the file of the expansion
        if !is_in_file {
            bind_memory_expansion(db, call, &expansion);
        }
        Ok(expansion)
    };
    let Some(content) = preserved_expansion_content(db, &def, call, &crate_, store_range_map)
    else {
        let expansion = expand()?;
        // A call of an ephemeral tree is expanded anew for every new tree, so the values of
        // the expansion go with those of the tree of the call
        if !call.tree_id().is_physical() && expansion.file.file_id().is_none() {
            db.add_derived_tree(call.node_key(), expansion.file.syntax(db).tree_id());
        }
        return Ok(expansion);
    };
    db.preserved(
        PRESERVED_MEMORY_EXPANSIONS,
        call.node_key(),
        content,
        Deps::CARGO,
        expand,
        |expansion, how| {
            if how == Rebind::Reclaimed {
                // The values cached for the nodes of the expansion depend on its context
                db.drop_tree_caches(expansion.file.syntax(db).tree_id());
            }
            bind_memory_expansion(db, call, expansion);
        },
    )
}

/// The namespace of the in-memory expansions of macro calls in function bodies, which outlive
/// the changes of their files: an expansion is found again by the content of its call, so an
/// edit elsewhere in the file neither expands nor parses the call again.
pub const PRESERVED_MEMORY_EXPANSIONS: CacheNs =
    CacheNs::new("org.rust.lang.core.macros.PRESERVED_MEMORY_EXPANSIONS");

/// The content an in-memory expansion of `call` by `def` is preserved under (see
/// [`PRESERVED_MEMORY_EXPANSIONS`]): everything the expansion and its parsing depend on. `None`
/// if the expansion must not be preserved: calls of ephemeral trees, which never change,
/// item expansions, which live in files of their own, and calls whose expansions are not
/// cached at all.
fn preserved_expansion_content(
    db: &RoverDb,
    def: &RsMacroDataWithHash<RsMacroData>,
    call: &AnyRsPossibleMacroCall,
    crate_: &CrateRef,
    store_range_map: bool,
) -> Option<u64> {
    if !call.tree_id().is_physical() {
        return None;
    }
    let context = call.expansion_context(db);
    if context == MacroExpansionContext::Item {
        return None;
    }
    let mix_hash = expansion_mix_hash(db, def, call)?;
    let mut hasher = FxHasher::default();
    (mix_hash, context, crate_.id(), store_range_map).hash(&mut hasher);
    Some(hasher.finish())
}

/// Links the elements of the in-memory expansion of `call` to the call and its context.
fn bind_memory_expansion(db: &RoverDb, call: &AnyRsPossibleMacroCall, expansion: &MacroExpansion) {
    let context = call
        .context_to_set_for_expansion(db)
        .and_then(AnyRsElement::from_psi_node);
    for element in expansion.elements() {
        element.set_expanded_from(db, call);
        if let Some(context) = &context {
            element.set_expanded_element_context(db, context);
        }
    }
    if let Some(context) = &context {
        expansion.file.set_rs_file_context(db, context, true);
        let depth = context
            .containing_rs_file_skipping_code_fragments(db)
            .map_or(0, |file| macro_expansion_depth(db, &file));
        expansion
            .file
            .syntax_node(db)
            .syntax()
            .tree_root()
            .user_data()
            .put(&MACRO_EXPANSION_DEPTH, depth + 1);
    }
}

/// The number of in-memory expansions `file` is nested in; 0 for physical files.
fn macro_expansion_depth(db: &RoverDb, file: &RsFile) -> u32 {
    if let Some(expansion) = file
        .file_id()
        .and_then(|file_id| MemoryExpansionFiles::find(db, file_id))
    {
        return expansion.depth(db);
    }
    file.psi_node()
        .as_ast()
        .and_then(|root| {
            root.syntax()
                .tree_root()
                .user_data()
                .get(&MACRO_EXPANSION_DEPTH)
        })
        .map_or(0, |depth| *depth)
}

fn mem_expansion_result(
    db: &RoverDb,
    call: &AnyRsPossibleMacroCall,
    result: Result<MacroExpansion, GetMacroExpansionError>,
) -> MacroExpansionCachedResult {
    MacroExpansionCachedResult::new(result, mem_expansion_deps(db, call))
}

/// The dependencies of in-memory expansions. Non-physical trees are immutable, and changes
/// inside macro calls are not Rust structure modifications, so both depend on the tree of
/// the call.
fn mem_expansion_deps(db: &RoverDb, call: &AnyRsPossibleMacroCall) -> Deps {
    let structure_deps = rust_structure_or_any_psi_modification_tracker(db, call);
    let is_physical = call.psi().file_id().is_some();
    if !is_physical || matches!(call, AnyRsPossibleMacroCall::MacroCall(_)) {
        structure_deps.with_tree(call.tree_id())
    } else {
        structure_deps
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macros::range_map::MappedTextRange;

    #[test]
    fn crate_and_expansion_name_of_expansion_path() {
        assert_eq!(
            crate_and_expansion_name("/rust_expanded_macros/abcdefgh/42/a/b/ab12_0_7.rs"),
            Some((CratePersistentId(42), "ab12_0_7.rs".to_owned()))
        );
        assert_eq!(
            crate_and_expansion_name("/rust_expanded_macros/abcdefgh/x/a/b/ab12_0_7.rs"),
            None
        );
        assert_eq!(crate_and_expansion_name("/a/b/c"), None);
    }

    #[test]
    fn stale_expansion_storages_are_evicted() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let now = SystemTime::now();
        let day = Duration::from_secs(24 * 60 * 60);
        let storage = |name: &str, size: usize, age_days: u32| {
            let path = base.join(name);
            std::fs::write(&path, vec![0u8; size]).unwrap();
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(now - day * age_days).unwrap();
            path
        };
        let current = storage("current.dat", 10, 100);
        let old = storage("old.dat", 10, 40);
        let recent = storage("recent.dat", 10, 1);
        let older_recent = storage("older-recent.dat", 10, 2);
        let oldest_recent = storage("oldest-recent.dat", 10, 3);
        let other = storage("corruption.marker", 10, 100);

        evict_stale_storages(base, &current, now, day * 30, 35);

        let exists = |path: &Path| path.exists();
        assert!(exists(&current) && exists(&other));
        assert!(!exists(&old), "too old");
        assert!(exists(&recent) && exists(&older_recent));
        assert!(!exists(&oldest_recent), "over the size limit");
    }

    #[test]
    fn random_directory_names() {
        let name = random_lowercase_alphabetic(8);
        assert_eq!(name.len(), 8);
        assert!(name.bytes().all(|it| it.is_ascii_lowercase()));
    }

    #[test]
    fn storage_round_trip() {
        let storage = StoredItem::Dir {
            name: "project".to_owned(),
            timestamp: 1,
            children: vec![StoredItem::Dir {
                name: "1".to_owned(),
                timestamp: 2,
                children: vec![
                    StoredItem::File {
                        name: "ab_0_1.rs".to_owned(),
                        timestamp: 3,
                        length: 9,
                        content: Some("struct S;".to_owned()),
                        range_map: Some(RangeMap::from_range(MappedTextRange::new(0, 7, 1))),
                    },
                    StoredItem::File {
                        name: "cd_0_1.rs".to_owned(),
                        timestamp: 4,
                        length: 5,
                        content: None,
                        range_map: None,
                    },
                ],
            }],
        };
        let mut buffer = Vec::new();
        storage.write_to(&mut buffer).unwrap();
        assert_eq!(
            StoredItem::read_from(&mut buffer.as_slice()).unwrap(),
            storage
        );
        assert!(StoredItem::read_from(&mut &buffer[..buffer.len() - 1]).is_err());

        let saved = SavedExpansions {
            dir: storage.clone(),
            crate_roots: vec![("1".to_owned(), "file:///project/src/main.rs".to_owned())],
        };
        let mut buffer = Vec::new();
        saved.write_to(&mut buffer).unwrap();
        assert_eq!(
            SavedExpansions::read_from(&mut buffer.as_slice()).unwrap(),
            saved
        );

        let mut files = Vec::new();
        let StoredItem::Dir { children, .. } = &storage else {
            unreachable!()
        };
        for child in children {
            child.for_each_file("", &mut |path, content, range_map| {
                files.push((path.to_owned(), content.to_owned(), range_map.is_some()));
            });
        }
        assert_eq!(
            files,
            [("1/ab_0_1.rs".to_owned(), "struct S;".to_owned(), true)]
        );
    }

    #[test]
    fn single_inclusion_point_candidates() {
        assert_eq!(single(vec![1]), Some(1));
        assert_eq!(single(Vec::<i32>::new()), None);
        assert_eq!(single(vec![1, 2]), None);
    }

    #[test]
    fn macros_fingerprint_ignores_function_bodies() {
        use rover_base::text::{TextRange, TextSize};
        use rover_db::Change;
        use rover_syntax::text_edit::TextEdit;

        use crate::psi::element::test_utils::{add_file, db_with_stubs};

        let db = Arc::new(db_with_stubs());
        RsPsiManager::install(&db);
        let file = add_file(
            &db,
            "/main.rs",
            "fn foo() { let x = 1; bar!(x); }\nmacro_rules! m { () => {} }\nm!();\nmod a { m!(); }\n",
        );
        assert_eq!(macros_fingerprint(&db, file), None);
        db.rust_syntax(file).unwrap();
        let edit = |from: &str, to: &str| {
            let text = db.file_text(file).unwrap();
            let start = text.find(from).unwrap() as u32;
            let range = TextRange::at(TextSize::new(start), TextSize::of(from));
            db.apply_change(
                Change::new()
                    .edit_file(file, TextEdit::replace(range, to))
                    .clone(),
            )
            .unwrap();
            macros_fingerprint(&db, file).unwrap()
        };
        let initial = macros_fingerprint(&db, file).unwrap();
        assert_eq!(edit("x = 1", "x = 12"), initial);
        assert_eq!(edit("bar!(x)", "bar!(x, x)"), initial);
        let call_changed = edit("m!();\n", "m!(1);\n");
        assert_ne!(call_changed, initial);
        let nested_call_changed = edit("{ m!(); }", "{ m!(2); }");
        assert_ne!(nested_call_changed, call_changed);
        assert_ne!(edit("() => {}", "() => { 1 }"), nested_call_changed);
    }
}
