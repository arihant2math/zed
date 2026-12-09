//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/crates/local/CratesLocalIndexServiceImpl.kt

use std::any::Any;
use std::env;
use std::fmt;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Weak};

use parking_lot::{Mutex, RwLock};
use rover_base::cancel::CancellationToken;
use rover_base::openapiext::RsPathManager;
use rover_base::task_queue::{RsBackgroundTaskQueue, RsTask};
use rover_base::vfs::VfsEvent;
use rover_db::RoverDb;
use rustc_hash::FxHashMap;
use serde::Deserialize;

use super::crates_local_index_service::{
    CargoRegistryCrate, CargoRegistryCrateVersion, CratesLocalIndexService, Error, InternalError,
};

const CARGO_REGISTRY_INDEX_TAG: &str = "origin/HEAD";
const INVALID_COMMIT_HASH: &str = "<invalid>";
const CRATES_INDEX_VERSION: i32 = 1;

/// Crates.io index hash is permanent.
/// See <https://github.com/rust-lang/cargo/issues/8572>.
const CRATES_IO_HASH: &str = "github.com-1ecc6299db9ec823";
const CORRUPTION_MARKER_NAME: &str = "corruption.marker";

/// Crates local index, created from the user's cargo registry index on the host machine. Used
/// for dependency code insight in the project's `Cargo.toml`.
pub struct CratesLocalIndexServiceImpl {
    this: Weak<CratesLocalIndexServiceImpl>,
    db: Weak<RoverDb>,
    queue: RsBackgroundTaskQueue,
    /// Writes happen only through [`CratesLocalIndexServiceImpl::state_transition`].
    inner_state: RwLock<InnerState>,
    /// Non-zero while the index performs a [`CratesLocalIndexUpdateTask`].
    update_task_count: AtomicI32,
}

#[derive(Clone)]
enum InnerState {
    Loading,
    Loaded(Arc<CratesLocalIndexServiceImplInner>),
    Err(InternalError),
    Disposed,
}

impl PartialEq for InnerState {
    fn eq(&self, other: &InnerState) -> bool {
        match (self, other) {
            (InnerState::Loading, InnerState::Loading)
            | (InnerState::Disposed, InnerState::Disposed) => true,
            (InnerState::Loaded(a), InnerState::Loaded(b)) => Arc::ptr_eq(a, b),
            (InnerState::Err(a), InnerState::Err(b)) => a == b,
            _ => false,
        }
    }
}

impl fmt::Debug for InnerState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InnerState::Loading => f.write_str("InnerState.Loading"),
            InnerState::Loaded(inner) => write!(f, "Loaded(inner={inner:?})"),
            InnerState::Err(err) => write!(f, "Err(err={err})"),
            InnerState::Disposed => f.write_str("InnerState.Disposed"),
        }
    }
}

impl CratesLocalIndexServiceImpl {
    /// Creates the service and starts loading the index in the background.
    pub fn new(db: &Arc<RoverDb>) -> Arc<CratesLocalIndexServiceImpl> {
        let service = Arc::new_cyclic(|this| CratesLocalIndexServiceImpl {
            this: this.clone(),
            db: Arc::downgrade(db),
            queue: RsBackgroundTaskQueue::default(),
            inner_state: RwLock::new(InnerState::Loading),
            update_task_count: AtomicI32::new(0),
        });
        service.load_async();
        service
    }

    fn is_updating(&self) -> bool {
        self.update_task_count.load(Ordering::SeqCst) != 0
    }

    /// Avoid heavy operations in `action`.
    ///
    /// Returns the new state, or `None` if the state is not changed.
    fn state_transition(
        &self,
        action: impl FnOnce(&InnerState) -> InnerState,
    ) -> Option<InnerState> {
        todo!()
    }

    fn load_async(&self) {
        todo!()
    }

    fn handle_errors<T>(
        &self,
        action: impl FnOnce(&CratesLocalIndexServiceImplInner) -> io::Result<T>,
    ) -> Result<T, Error> {
        todo!()
    }

    fn on_persistent_hash_map_error(
        &self,
        last_inner: &Arc<CratesLocalIndexServiceImplInner>,
        e: io::Error,
    ) -> InternalError {
        todo!()
    }

    pub fn recover_if_needed(&self) {
        todo!()
    }

    pub fn has_interesting_event(&self, events: &[VfsEvent]) -> bool {
        todo!()
    }

    pub fn update_index(&self) {
        todo!()
    }

    fn update_index_with_inner(&self, inner: &Arc<CratesLocalIndexServiceImplInner>) {
        todo!()
    }

    pub fn dispose(&self) {
        todo!()
    }

    /// Called from a background thread.
    fn update_task_failed(&self, inner: &Arc<CratesLocalIndexServiceImplInner>, err: InternalError) {
        todo!()
    }

    fn update_task_finished(&self) {
        todo!()
    }

    /// Blocks until the index is loaded and no update is running. For tests only.
    pub fn await_loaded_and_updated(&self) {
        todo!()
    }

    fn base_crates_local_index_dir() -> Option<PathBuf> {
        Some(RsPathManager::plugin_dir_in_system()?.join("crates-local-index"))
    }

    fn corruption_marker_file() -> Option<PathBuf> {
        Some(Self::base_crates_local_index_dir()?.join(CORRUPTION_MARKER_NAME))
    }

    fn cargo_home() -> PathBuf {
        env::var_os("CARGO_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| env::home_dir().unwrap_or_default().join(".cargo/"))
    }

    /// Currently, for crates.io only.
    fn cargo_registry_index_path() -> PathBuf {
        Self::cargo_home()
            .join("registry/index/")
            .join(CRATES_IO_HASH)
            .join(".git/")
    }

    /// Marks the index as corrupted so it is rebuilt on the next start. Must not load the
    /// service.
    pub fn invalidate_caches() -> io::Result<()> {
        todo!()
    }

    pub fn reset_index_if_needed() -> io::Result<()> {
        todo!()
    }
}

impl CratesLocalIndexService for CratesLocalIndexServiceImpl {
    fn get_crate(&self, crate_name: &str) -> Result<Option<CargoRegistryCrate>, Error> {
        self.handle_errors(|inner| inner.get_crate(crate_name))
    }

    fn get_all_crate_names(&self) -> Result<Vec<String>, Error> {
        self.handle_errors(CratesLocalIndexServiceImplInner::get_all_crate_names)
    }

    fn into_any(self: Arc<Self>) -> Arc<dyn Any + Send + Sync> {
        self
    }
}

#[derive(Debug)]
struct CratesLocalIndexServiceImplInner {
    cargo_registry_index_path: PathBuf,
    crates: PersistentCratesMap,
    cargo_registry_index_refs_location: PathBuf,
    indexed_commit_hash_file: PathBuf,
    /// Read and mutated only within [`CratesLocalIndexUpdateTask`], so there is no concurrent
    /// access.
    indexed_commit_hash: Mutex<String>,
    is_closed: Mutex<bool>,
}

impl CratesLocalIndexServiceImplInner {
    fn get_crate(&self, crate_name: &str) -> io::Result<Option<CargoRegistryCrate>> {
        self.crates.get(crate_name)
    }

    fn get_all_crate_names(&self) -> io::Result<Vec<String>> {
        todo!()
    }

    fn write_crates_update(&self, update: &CratesUpdate) -> io::Result<()> {
        todo!()
    }

    fn create_update_task(
        self: &Arc<Self>,
        on_error: impl Fn(&Arc<CratesLocalIndexServiceImplInner>, InternalError) + Send + 'static,
        on_finish: impl FnOnce() + Send + 'static,
    ) -> CratesLocalIndexUpdateTask {
        todo!()
    }

    fn close(&self) {
        todo!()
    }

    fn try_create(
        cargo_registry_index_path: &Path,
        base_crates_local_registry_dir: &Path,
    ) -> Result<Arc<CratesLocalIndexServiceImplInner>, InternalError> {
        todo!()
    }

    fn read_commit_hash(indexed_commit_hash_file: &Path) -> String {
        todo!()
    }

    fn write_commit_hash(indexed_commit_hash_file: &Path, hash: &str) -> io::Result<()> {
        todo!()
    }

    fn catch_and_warn(runnable: impl FnOnce() -> io::Result<()>) {
        todo!()
    }
}

/// An on-disk map from crate names to crates, the equivalent of IntelliJ's `PersistentHashMap`
/// with [`CrateExternalizer`] values.
#[derive(Debug)]
struct PersistentCratesMap {
    path: PathBuf,
    version: i32,
    crates: RwLock<FxHashMap<String, CargoRegistryCrate>>,
    is_dirty: Mutex<bool>,
}

impl PersistentCratesMap {
    fn open(path: &Path, version: i32) -> io::Result<PersistentCratesMap> {
        todo!()
    }

    /// Opens the map, calling `clean` and retrying once if the stored data is broken.
    fn open_clean_or_reset_broken(
        path: &Path,
        version: i32,
        clean: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<PersistentCratesMap> {
        todo!()
    }

    fn get(&self, name: &str) -> io::Result<Option<CargoRegistryCrate>> {
        todo!()
    }

    fn process_keys(&self, processor: impl FnMut(&str)) -> io::Result<()> {
        todo!()
    }

    fn put(&self, name: String, crate_: CargoRegistryCrate) -> io::Result<()> {
        todo!()
    }

    /// Saves everything to the disk.
    fn force(&self) -> io::Result<()> {
        todo!()
    }

    fn close(&self) -> io::Result<()> {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CratesUpdate {
    updated_crates: Vec<(String, CargoRegistryCrate)>,
    new_head_hash: String,
}

/// Reads the crates changed since the last indexed commit from the cargo registry index
/// repository, using the `git` CLI.
struct CratesLocalIndexUpdateTask {
    cargo_registry_index_path: PathBuf,
    indexed_commit_hash_getter: Box<dyn Fn() -> String + Send>,
    write_crates_update: Box<dyn Fn(&CratesUpdate) -> io::Result<()> + Send>,
    on_error: Box<dyn Fn(InternalError) + Send>,
    on_finish: Option<Box<dyn FnOnce() + Send>>,
}

impl CratesLocalIndexUpdateTask {
    fn read_registry_head_commit_hash(&self) -> io::Result<String> {
        todo!()
    }

    fn read_new_crates(
        &self,
        indicator: &CancellationToken,
        new_head_hash: &str,
        prev_head_hash: &str,
    ) -> io::Result<Vec<(String, CargoRegistryCrate)>> {
        todo!()
    }

    fn resolve_tree_object(&self, hash: &str) -> io::Result<Option<String>> {
        todo!()
    }
}

impl RsTask for CratesLocalIndexUpdateTask {
    fn title(&self) -> String {
        rover_base::bundle::RsBundle::message("progress.title.loading.cargo.registry.index", &[])
    }

    fn run(&mut self, indicator: &CancellationToken) {
        todo!()
    }

    fn on_finished(&mut self) {
        if let Some(on_finish) = self.on_finish.take() {
            on_finish();
        }
    }
}

/// Serializes crates in the format of Java's `DataOutput`.
struct CrateExternalizer;

impl CrateExternalizer {
    fn save(out: &mut dyn Write, value: &CargoRegistryCrate) -> io::Result<()> {
        todo!()
    }

    fn read(inp: &mut dyn Read) -> io::Result<CargoRegistryCrate> {
        todo!()
    }
}

/// A line of a crate file in the cargo registry index.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ParsedVersion {
    pub name: String,
    pub vers: String,
    pub yanked: bool,
    pub features: FxHashMap<String, Vec<String>>,
}

fn crate_from_json(json: &str) -> serde_json::Result<CargoRegistryCrateVersion> {
    let parsed_version: ParsedVersion = serde_json::from_str(json)?;
    Ok(CargoRegistryCrateVersion {
        version: parsed_version.vers,
        is_yanked: parsed_version.yanked,
        features: parsed_version.features.into_keys().collect(),
    })
}
