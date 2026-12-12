//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/crates/local/CratesLocalIndexServiceImpl.kt

use std::any::Any;
use std::borrow::Cow;
use std::env;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::Duration;

use camino::Utf8Path;
use parking_lot::{Mutex, RwLock};
use rover_base::cancel::{CancellationToken, check_canceled};
use rover_base::openapiext::RsPathManager;
use rover_base::stdext::PathExt;
use rover_base::task_queue::{RsBackgroundTaskQueue, RsTask};
use rover_base::vfs::{VfsEvent, VfsPath, VirtualFile};
use rover_db::RoverDb;
use rover_db::persistent::read_exact_at;
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};
use serde::Deserialize;
use serde::de::IgnoredAny;

use super::crates_local_index_service::{
    CargoRegistryCrate, CargoRegistryCrateVersion, CratesLocalIndexService, Error, InternalError,
};

const CARGO_REGISTRY_INDEX_TAG: &str = "origin/HEAD";
const INVALID_COMMIT_HASH: &str = "<invalid>";
const CRATES_INDEX_VERSION: i32 = 1;

/// Directory names of the crates.io git index, newest first.
///
/// The hash was meant to be permanent (see <https://github.com/rust-lang/cargo/issues/8572>),
/// but cargo 1.85 switched to a stable hash algorithm, which changed it.
const CRATES_IO_HASHES: [&str; 2] = ["github.com-25cdd57fae9f0462", "github.com-1ecc6299db9ec823"];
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
    /// Nothing asked for the index yet.
    Unloaded,
    Loading,
    Loaded(Arc<CratesLocalIndexServiceImplInner>),
    Err(InternalError),
    Disposed,
}

impl PartialEq for InnerState {
    fn eq(&self, other: &InnerState) -> bool {
        match (self, other) {
            (InnerState::Unloaded, InnerState::Unloaded)
            | (InnerState::Loading, InnerState::Loading)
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
            InnerState::Unloaded => f.write_str("InnerState.Unloaded"),
            InnerState::Loading => f.write_str("InnerState.Loading"),
            InnerState::Loaded(inner) => write!(f, "Loaded(inner={inner:?})"),
            InnerState::Err(err) => write!(f, "Err(err={err})"),
            InnerState::Disposed => f.write_str("InnerState.Disposed"),
        }
    }
}

impl CratesLocalIndexServiceImpl {
    /// Creates the service. The index is loaded in the background on the first query.
    pub fn new(db: &Arc<RoverDb>) -> Arc<CratesLocalIndexServiceImpl> {
        Arc::new_cyclic(|this| CratesLocalIndexServiceImpl {
            this: this.clone(),
            db: Arc::downgrade(db),
            queue: RsBackgroundTaskQueue::default(),
            inner_state: RwLock::new(InnerState::Unloaded),
            update_task_count: AtomicI32::new(0),
        })
    }

    /// Starts loading the index unless it is already loading or loaded.
    fn ensure_loading(&self) {
        let new_state = self.state_transition(|old_state| match old_state {
            InnerState::Unloaded => InnerState::Loading,
            _ => old_state.clone(),
        });
        if new_state.is_some() {
            self.load_async();
        }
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
        let mut state = self.inner_state.write();
        let new_state = action(&state);
        let old_state = std::mem::replace(&mut *state, new_state.clone());
        if new_state != old_state {
            tracing::debug!(
                "CratesLocalIndexService state transition {old_state:?} -> {new_state:?}"
            );
            Some(new_state)
        } else {
            None
        }
    }

    fn load_async(&self) {
        tracing::debug!("Loading CratesLocalIndexService");
        let Some(this) = self.this.upgrade() else {
            return;
        };
        let spawned = thread::Builder::new()
            .name("CratesLocalIndexService".to_owned())
            .spawn(move || this.load());
        if let Err(e) = spawned {
            tracing::error!("Failed to start loading CratesLocalIndexService: {e}");
        }
    }

    fn load(&self) {
        if let Err(e) = Self::reset_index_if_needed() {
            tracing::error!("{e}");
        }

        let inner = match Self::base_crates_local_index_dir() {
            Some(base_dir) => CratesLocalIndexServiceImplInner::try_create(
                &Self::cargo_registry_index_path(),
                &base_dir,
            ),
            None => Err(InternalError::PersistentHashMapInitError {
                path: PathBuf::from("crates-local-index"),
                message: "the system directory is unknown".to_owned(),
            }),
        };
        let inner = inner.and_then(|inner| self.watch_registry_refs(inner));

        let mut loaded = None;
        self.state_transition(|old_state| match old_state {
            InnerState::Unloaded | InnerState::Loading => match &inner {
                Ok(inner) => {
                    self.update_task_count.fetch_add(1, Ordering::SeqCst);
                    loaded = Some(inner.clone());
                    InnerState::Loaded(inner.clone())
                }
                Err(err) => InnerState::Err(err.clone()),
            },
            InnerState::Loaded(_) | InnerState::Err(_) => {
                tracing::error!("unreachable: CratesLocalIndexService loaded twice");
                if let Ok(inner) = &inner {
                    inner.close();
                }
                old_state.clone()
            }
            InnerState::Disposed => {
                if let Ok(inner) = &inner {
                    inner.close();
                }
                InnerState::Disposed
            }
        });
        if let Some(inner) = loaded {
            self.run_update_task(&inner);
        }

        tracing::debug!("Loading CratesLocalIndexService finished");
    }

    /// Makes the VFS aware of the refs of the cargo registry index, so their changes are
    /// reported to the listeners.
    fn watch_registry_refs(
        &self,
        inner: Arc<CratesLocalIndexServiceImplInner>,
    ) -> Result<Arc<CratesLocalIndexServiceImplInner>, InternalError> {
        let Some(db) = self.db.upgrade() else {
            return Ok(inner);
        };
        let refs_location = &inner.cargo_registry_index_refs_location;
        let vfs = db.vfs();
        let refs_path = Utf8Path::from_path(refs_location).map(VfsPath::new_local);
        let Some(refs_file) = refs_path.as_ref().and_then(|path| vfs.find_file(path)) else {
            tracing::error!(
                "Failed to subscribe to cargo registry changes in {}",
                refs_location.display()
            );
            inner.close();
            return Err(InternalError::NoCargoIndex {
                path: refs_location.clone(),
            });
        };
        // The VFS fills up lazily, so the children have to be visited explicitly.
        visit_files_recursively(&refs_file);
        vfs.refresh(&refs_file.path());
        Ok(inner)
    }

    fn handle_errors<T>(
        &self,
        action: impl FnOnce(&CratesLocalIndexServiceImplInner) -> io::Result<T>,
    ) -> Result<T, Error> {
        if self.is_updating() {
            return Err(Error::Updating);
        }
        let inner_state = self.inner_state.read().clone();
        match inner_state {
            InnerState::Unloaded => {
                self.ensure_loading();
                Err(Error::NotYetLoaded)
            }
            InnerState::Loading => Err(Error::NotYetLoaded),
            InnerState::Loaded(inner) => {
                action(&inner).map_err(|e| self.on_persistent_hash_map_error(&inner, e).into())
            }
            InnerState::Err(err) => Err(err.into()),
            InnerState::Disposed => Err(Error::Disposed),
        }
    }

    fn on_persistent_hash_map_error(
        &self,
        last_inner: &Arc<CratesLocalIndexServiceImplInner>,
        e: io::Error,
    ) -> InternalError {
        let err = InternalError::PersistentHashMapReadError {
            message: e.to_string(),
        };
        self.state_transition(|old_state| match old_state {
            InnerState::Loaded(inner) if Arc::ptr_eq(inner, last_inner) => {
                last_inner.close();
                InnerState::Err(err.clone())
            }
            _ => old_state.clone(),
        });
        tracing::warn!("{e}");
        err
    }

    pub fn recover_if_needed(&self) {
        let new_state = self.state_transition(|old_state| match old_state {
            InnerState::Err(_) => InnerState::Loading,
            _ => old_state.clone(),
        });

        if new_state.is_some() {
            self.load_async();
        }
    }

    pub fn has_interesting_event(&self, events: &[VfsEvent]) -> bool {
        let InnerState::Loaded(inner) = self.inner_state.read().clone() else {
            return false;
        };
        let refs_location = &inner.cargo_registry_index_refs_location;
        events.iter().any(|event| {
            event
                .path
                .as_local()
                .is_some_and(|path| path.as_std_path().starts_with(refs_location))
        })
    }

    pub fn update_index(&self) {
        let InnerState::Loaded(inner) = self.inner_state.read().clone() else {
            return;
        };
        self.update_index_with_inner(&inner);
    }

    fn update_index_with_inner(&self, inner: &Arc<CratesLocalIndexServiceImplInner>) {
        self.update_task_count.fetch_add(1, Ordering::SeqCst);
        self.run_update_task(inner);
    }

    /// Runs an update task, the update task counter must already account for it.
    fn run_update_task(&self, inner: &Arc<CratesLocalIndexServiceImplInner>) {
        let on_error_this = self.this.clone();
        let on_finish_this = self.this.clone();
        let task = inner.create_update_task(
            move |inner, err| {
                if let Some(this) = on_error_this.upgrade() {
                    this.update_task_failed(inner, err);
                }
            },
            move || {
                if let Some(this) = on_finish_this.upgrade() {
                    this.update_task_finished();
                }
            },
        );
        self.queue.run(Box::new(task));
    }

    pub fn dispose(&self) {
        self.queue.dispose();
        self.state_transition(|old_state| {
            if let InnerState::Loaded(inner) = old_state {
                inner.close();
            }
            InnerState::Disposed
        });
    }

    /// Called from a background thread.
    fn update_task_failed(
        &self,
        inner: &Arc<CratesLocalIndexServiceImplInner>,
        err: InternalError,
    ) {
        self.state_transition(|old_state| match old_state {
            InnerState::Loaded(loaded) if Arc::ptr_eq(loaded, inner) => InnerState::Err(err),
            _ => old_state.clone(),
        });
    }

    fn update_task_finished(&self) {
        self.update_task_count.fetch_sub(1, Ordering::SeqCst);
    }

    /// Blocks until the index is loaded and no update is running. For tests only.
    pub fn await_loaded_and_updated(&self) {
        self.ensure_loading();
        while matches!(*self.inner_state.read(), InnerState::Loading) || self.is_updating() {
            thread::sleep(Duration::from_millis(10));
        }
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
    ///
    /// Picks the first existing index among the known directory names, the newest name if
    /// none exists.
    fn cargo_registry_index_path() -> PathBuf {
        let registry_index = Self::cargo_home().join("registry/index/");
        let candidates = CRATES_IO_HASHES.map(|hash| registry_index.join(hash).join(".git/"));
        candidates
            .iter()
            .find(|path| path.join("refs").exists())
            .unwrap_or(&candidates[0])
            .clone()
    }

    /// Marks the index as corrupted so it is rebuilt on the next start. Must not load the
    /// service.
    pub fn invalidate_caches() -> io::Result<()> {
        let marker = Self::corruption_marker_file().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "the system directory is unknown")
        })?;
        if let Some(parent) = marker.parent() {
            fs::create_dir_all(parent)?;
        }
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&marker)?;
        Ok(())
    }

    pub fn reset_index_if_needed() -> io::Result<()> {
        let (Some(base_dir), Some(marker)) = (
            Self::base_crates_local_index_dir(),
            Self::corruption_marker_file(),
        ) else {
            return Ok(());
        };
        if marker.exists() {
            base_dir.clean_directory()?;
        }
        Ok(())
    }
}

fn visit_files_recursively(file: &VirtualFile<'_>) {
    for child in file.children() {
        visit_files_recursively(&child);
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
        let mut crate_names = Vec::new();
        self.crates
            .process_keys(|name| crate_names.push(name.to_owned()))?;
        Ok(crate_names)
    }

    fn write_crates_update(&self, update: &CratesUpdate) -> io::Result<()> {
        {
            let is_closed = self.is_closed.lock();
            if *is_closed {
                return Ok(());
            }
            // An extra protection from a crash.
            Self::write_commit_hash(&self.indexed_commit_hash_file, INVALID_COMMIT_HASH)?;
        }

        for (name, crate_) in &update.updated_crates {
            self.crates.put(name, crate_)?;
        }

        self.crates.force()?;

        let is_closed = self.is_closed.lock();
        if *is_closed {
            return Ok(());
        }
        // The new hash is written only if the crates were written successfully.
        Self::write_commit_hash(&self.indexed_commit_hash_file, &update.new_head_hash)?;
        *self.indexed_commit_hash.lock() = update.new_head_hash.clone();
        Ok(())
    }

    fn create_update_task(
        self: &Arc<Self>,
        on_error: impl Fn(&Arc<CratesLocalIndexServiceImplInner>, InternalError) + Send + 'static,
        on_finish: impl FnOnce() + Send + 'static,
    ) -> CratesLocalIndexUpdateTask {
        let getter_inner = self.clone();
        let writer_inner = self.clone();
        let error_inner = self.clone();
        CratesLocalIndexUpdateTask {
            cargo_registry_index_path: self.cargo_registry_index_path.clone(),
            indexed_commit_hash_getter: Box::new(move || {
                getter_inner.indexed_commit_hash.lock().clone()
            }),
            write_crates_update: Box::new(move |update| writer_inner.write_crates_update(update)),
            on_error: Box::new(move |err| on_error(&error_inner, err)),
            on_finish: Some(Box::new(on_finish)),
        }
    }

    fn close(&self) {
        *self.is_closed.lock() = true;
        Self::catch_and_warn(|| self.crates.close());
    }

    fn try_create(
        cargo_registry_index_path: &Path,
        base_crates_local_registry_dir: &Path,
    ) -> Result<Arc<CratesLocalIndexServiceImplInner>, InternalError> {
        let cargo_registry_index_refs_path = cargo_registry_index_path.join("refs");

        if !cargo_registry_index_path.exists() || !cargo_registry_index_refs_path.exists() {
            return Err(InternalError::NoCargoIndex {
                path: cargo_registry_index_path.to_owned(),
            });
        }

        let indexed_commit_hash_file = base_crates_local_registry_dir.join("indexed-commit-hash");
        let mut indexed_commit_hash = Self::read_commit_hash(&indexed_commit_hash_file);

        if indexed_commit_hash == INVALID_COMMIT_HASH
            && base_crates_local_registry_dir.exists()
            && let Err(e) = base_crates_local_registry_dir.clean_directory()
        {
            tracing::error!(
                "Cannot clean directory {}: {e}",
                base_crates_local_registry_dir.display()
            );
        }

        let crates_file_path = base_crates_local_registry_dir.join("crates-local-index");
        let crates = PersistentCratesMap::open_clean_or_reset_broken(
            &crates_file_path,
            CRATES_INDEX_VERSION,
            || {
                // Also deletes `indexed_commit_hash_file`.
                base_crates_local_registry_dir.clean_directory()?;
                indexed_commit_hash = INVALID_COMMIT_HASH.to_owned();
                Ok(())
            },
        );
        let crates = match crates {
            Ok(crates) => crates,
            Err(e) => {
                tracing::error!(
                    "Cannot open or create PersistentHashMap in {}: {e}",
                    crates_file_path.display()
                );
                return Err(InternalError::PersistentHashMapInitError {
                    path: crates_file_path,
                    message: e.to_string(),
                });
            }
        };

        Ok(Arc::new(CratesLocalIndexServiceImplInner {
            cargo_registry_index_path: cargo_registry_index_path.to_owned(),
            crates,
            cargo_registry_index_refs_location: cargo_registry_index_refs_path,
            indexed_commit_hash_file,
            indexed_commit_hash: Mutex::new(indexed_commit_hash),
            is_closed: Mutex::new(false),
        }))
    }

    fn read_commit_hash(indexed_commit_hash_file: &Path) -> String {
        if !indexed_commit_hash_file.exists() {
            return INVALID_COMMIT_HASH.to_owned();
        }
        fs::read_to_string(indexed_commit_hash_file).unwrap_or_else(|e| {
            tracing::warn!(
                "Cannot read file {}: {e}",
                indexed_commit_hash_file.display()
            );
            INVALID_COMMIT_HASH.to_owned()
        })
    }

    fn write_commit_hash(indexed_commit_hash_file: &Path, hash: &str) -> io::Result<()> {
        fs::write(indexed_commit_hash_file, hash)
    }

    fn catch_and_warn(runnable: impl FnOnce() -> io::Result<()>) {
        if let Err(e) = runnable() {
            tracing::warn!("{e}");
        }
    }
}

/// Identifies the files of [`PersistentCratesMap`].
const PERSISTENT_CRATES_MAP_MAGIC: u32 = 0x5243_4C49;

/// Where the serialized crate of a name is in the file of a [`PersistentCratesMap`].
#[derive(Debug, Clone, Copy)]
struct StoredCrate {
    offset: u64,
    len: u32,
}

#[derive(Default)]
struct CratesMapContents {
    /// The file the stored crates are read from.
    file: Option<File>,
    stored: FxHashMap<Box<str>, StoredCrate>,
    /// The crates put since the last [`PersistentCratesMap::force`], serialized by
    /// [`CrateExternalizer`].
    pending: FxHashMap<Box<str>, Box<[u8]>>,
}

impl CratesMapContents {
    fn len(&self) -> usize {
        self.stored.len()
            + self
                .pending
                .keys()
                .filter(|name| !self.stored.contains_key(*name))
                .count()
    }

    fn read_stored(&self, stored: StoredCrate, buf: &mut Vec<u8>) -> io::Result<()> {
        let file = self
            .file
            .as_ref()
            .ok_or_else(|| io::Error::other("the crates file is not open"))?;
        buf.resize(stored.len as usize, 0);
        read_exact_at(file, buf, stored.offset)
    }

    fn get(&self, name: &str) -> io::Result<Option<CargoRegistryCrate>> {
        if let Some(bytes) = self.pending.get(name) {
            return CrateExternalizer::read(&mut &bytes[..]).map(Some);
        }
        let Some(&stored) = self.stored.get(name) else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        self.read_stored(stored, &mut bytes)?;
        CrateExternalizer::read(&mut bytes.as_slice()).map(Some)
    }
}

/// An on-disk map from crate names to crates, the equivalent of IntelliJ's `PersistentHashMap`
/// with [`CrateExternalizer`] values.
///
/// Only the names and the positions of the crates in the file are kept in memory; crates are
/// read from the file on demand. Crates put since the last [`PersistentCratesMap::force`] are
/// kept serialized in memory until it atomically replaces the file with the current contents.
struct PersistentCratesMap {
    path: PathBuf,
    version: i32,
    contents: RwLock<CratesMapContents>,
    is_dirty: Mutex<bool>,
    is_closed: Mutex<bool>,
}

impl fmt::Debug for PersistentCratesMap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PersistentCratesMap")
            .field("path", &self.path)
            .field("version", &self.version)
            .field("len", &self.contents.read().len())
            .finish()
    }
}

impl PersistentCratesMap {
    fn open(path: &Path, version: i32) -> io::Result<PersistentCratesMap> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let map = PersistentCratesMap {
            path: path.to_owned(),
            version,
            contents: RwLock::new(CratesMapContents::default()),
            is_dirty: Mutex::new(false),
            is_closed: Mutex::new(false),
        };
        match File::open(path) {
            Ok(file) => {
                let stored =
                    Self::read_positions(&file, version).map_err(|e| corrupted(path, e))?;
                *map.contents.write() = CratesMapContents {
                    file: Some(file),
                    stored,
                    pending: FxHashMap::default(),
                };
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                *map.is_dirty.lock() = true;
                map.force()?;
            }
            Err(e) => return Err(e),
        }
        Ok(map)
    }

    /// Opens the map, calling `clean` and retrying once if the stored data is broken.
    fn open_clean_or_reset_broken(
        path: &Path,
        version: i32,
        clean: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<PersistentCratesMap> {
        match Self::open(path, version) {
            Ok(map) => return Ok(map),
            Err(e) => tracing::debug!("Resetting broken {}: {e}", path.display()),
        }
        clean()?;
        Self::open(path, version)
    }

    fn get(&self, name: &str) -> io::Result<Option<CargoRegistryCrate>> {
        self.check_not_closed()?;
        self.contents.read().get(name)
    }

    fn process_keys(&self, mut processor: impl FnMut(&str)) -> io::Result<()> {
        self.check_not_closed()?;
        let contents = self.contents.read();
        for name in contents.stored.keys() {
            processor(name);
        }
        for name in contents.pending.keys() {
            if !contents.stored.contains_key(name) {
                processor(name);
            }
        }
        Ok(())
    }

    fn put(&self, name: &str, crate_: &CargoRegistryCrate) -> io::Result<()> {
        self.check_not_closed()?;
        let mut bytes = Vec::new();
        CrateExternalizer::save(&mut bytes, crate_)?;
        self.contents
            .write()
            .pending
            .insert(name.into(), bytes.into_boxed_slice());
        *self.is_dirty.lock() = true;
        Ok(())
    }

    /// Saves everything to the disk.
    fn force(&self) -> io::Result<()> {
        self.check_not_closed()?;
        let mut is_dirty = self.is_dirty.lock();
        if !*is_dirty {
            return Ok(());
        }
        static TEMP_FILE_COUNTER: AtomicUsize = AtomicUsize::new(0);
        let mut temp_name = self.path.file_name().unwrap_or_default().to_owned();
        temp_name.push(format!(
            ".{}-{}.tmp",
            std::process::id(),
            TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let temp_path = self.path.with_file_name(temp_name);
        let mut contents = self.contents.write();
        let written = (|| {
            let mut out = PositionWriter::new(BufWriter::new(File::create(&temp_path)?));
            let stored = Self::write_crates(&mut out, self.version, &contents)?;
            out.inner
                .into_inner()
                .map_err(io::IntoInnerError::into_error)?
                .sync_all()?;
            fs::rename(&temp_path, &self.path)?;
            Ok((File::open(&self.path)?, stored))
        })();
        match written {
            Ok((file, stored)) => {
                *contents = CratesMapContents {
                    file: Some(file),
                    stored,
                    pending: FxHashMap::default(),
                };
            }
            Err(e) => {
                let _ = fs::remove_file(&temp_path);
                return Err(e);
            }
        }
        *is_dirty = false;
        Ok(())
    }

    fn close(&self) -> io::Result<()> {
        if *self.is_closed.lock() {
            return Ok(());
        }
        let result = self.force();
        *self.is_closed.lock() = true;
        *self.contents.write() = CratesMapContents::default();
        result
    }

    fn check_not_closed(&self) -> io::Result<()> {
        if *self.is_closed.lock() {
            return Err(io::Error::other(format!(
                "{} is already closed",
                self.path.display()
            )));
        }
        Ok(())
    }

    /// Reads the names of the crates in `file` and where their serialized crates are.
    fn read_positions(file: &File, version: i32) -> io::Result<FxHashMap<Box<str>, StoredCrate>> {
        let inp = &mut PositionReader::new(BufReader::with_capacity(1 << 20, file));
        let magic = read_i32(inp)? as u32;
        if magic != PERSISTENT_CRATES_MAP_MAGIC {
            return Err(invalid_data("unknown file format"));
        }
        let stored_version = read_i32(inp)?;
        if stored_version != version {
            return Err(invalid_data(format!(
                "version mismatch: expected {version}, found {stored_version}"
            )));
        }
        let len = read_i32(inp)?;
        let mut crates =
            FxHashMap::with_capacity_and_hasher(usize::try_from(len).unwrap_or(0), FxBuildHasher);
        for _ in 0..len {
            let name = read_utf(inp)?;
            let offset = inp.position;
            CrateExternalizer::skip(inp)?;
            let len = u32::try_from(inp.position - offset)
                .map_err(|_| invalid_data(format!("crate {name} is too large")))?;
            crates.insert(name.into_boxed_str(), StoredCrate { offset, len });
        }
        if inp.read(&mut [0])? != 0 {
            return Err(invalid_data("unexpected trailing data"));
        }
        Ok(crates)
    }

    /// Writes the crates of `contents`, returning where they are in the written file.
    fn write_crates<W: Write>(
        out: &mut PositionWriter<W>,
        version: i32,
        contents: &CratesMapContents,
    ) -> io::Result<FxHashMap<Box<str>, StoredCrate>> {
        let mut kept: Vec<(&str, StoredCrate)> = contents
            .stored
            .iter()
            .filter(|(name, _)| !contents.pending.contains_key(*name))
            .map(|(name, stored)| (&**name, *stored))
            .collect();
        // Reads the old file sequentially.
        kept.sort_unstable_by_key(|(_, stored)| stored.offset);

        write_i32(out, PERSISTENT_CRATES_MAP_MAGIC as i32)?;
        write_i32(out, version)?;
        write_len(out, kept.len() + contents.pending.len())?;
        let mut written = FxHashMap::with_capacity_and_hasher(
            kept.len() + contents.pending.len(),
            FxBuildHasher,
        );
        let mut write_crate = |out: &mut PositionWriter<W>, name: &str, bytes: &[u8]| {
            write_utf(out, name)?;
            let offset = out.position;
            out.write_all(bytes)?;
            let len = u32::try_from(bytes.len())
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "crate is too large"))?;
            written.insert(name.into(), StoredCrate { offset, len });
            io::Result::Ok(())
        };
        let mut buf = Vec::new();
        for (name, stored) in kept {
            contents.read_stored(stored, &mut buf)?;
            write_crate(out, name, &buf)?;
        }
        for (name, bytes) in &contents.pending {
            write_crate(out, name, bytes)?;
        }
        Ok(written)
    }
}

/// Counts the bytes read through it.
struct PositionReader<R> {
    inner: R,
    position: u64,
}

impl<R> PositionReader<R> {
    fn new(inner: R) -> PositionReader<R> {
        PositionReader { inner, position: 0 }
    }
}

impl<R: Read> Read for PositionReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.position += read as u64;
        Ok(read)
    }
}

/// Counts the bytes written through it.
struct PositionWriter<W> {
    inner: W,
    position: u64,
}

impl<W> PositionWriter<W> {
    fn new(inner: W) -> PositionWriter<W> {
        PositionWriter { inner, position: 0 }
    }
}

impl<W: Write> Write for PositionWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(buf)?;
        self.position += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn corrupted(path: &Path, e: io::Error) -> io::Error {
    invalid_data(format!("{} is corrupted: {e}", path.display()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CratesUpdate {
    updated_crates: Vec<(String, CargoRegistryCrate)>,
    new_head_hash: String,
}

/// Restricts the files of the registry index that are read.
enum IndexFileFilter {
    All,
    /// Only the files with these paths.
    Paths(FxHashSet<String>),
}

impl IndexFileFilter {
    fn includes(&self, path: &str) -> bool {
        match self {
            IndexFileFilter::All => true,
            IndexFileFilter::Paths(paths) => paths.contains(path),
        }
    }
}

/// The maximal number of concurrent `git cat-file` processes reading crate files.
const MAX_GIT_READ_JOBS: usize = 16;
/// Smaller batches are not worth an extra `git cat-file` process.
const MIN_FILES_PER_GIT_READ_JOB: usize = 1024;

type WriteCratesUpdate = dyn Fn(&CratesUpdate) -> io::Result<()> + Send;

/// Reads the crates changed since the last indexed commit from the cargo registry index
/// repository, using the `git` CLI.
struct CratesLocalIndexUpdateTask {
    cargo_registry_index_path: PathBuf,
    indexed_commit_hash_getter: Box<dyn Fn() -> String + Send>,
    write_crates_update: Box<WriteCratesUpdate>,
    on_error: Box<dyn Fn(InternalError) + Send>,
    on_finish: Option<Box<dyn FnOnce() + Send>>,
}

#[allow(
    clippy::disallowed_methods,
    reason = "git runs synchronously on the background task thread"
)]
impl CratesLocalIndexUpdateTask {
    fn read_update(&self, indicator: &CancellationToken) -> io::Result<Option<CratesUpdate>> {
        let indexed_commit_hash = (self.indexed_commit_hash_getter)();
        let new_head = self.read_registry_head_commit_hash()?;
        if new_head == indexed_commit_hash {
            return Ok(None);
        }

        check_canceled(indicator);

        let updated_crates = self.read_new_crates(indicator, &new_head, &indexed_commit_hash)?;
        Ok(Some(CratesUpdate {
            updated_crates,
            new_head_hash: new_head,
        }))
    }

    fn read_registry_head_commit_hash(&self) -> io::Result<String> {
        match self.rev_parse(CARGO_REGISTRY_INDEX_TAG)? {
            Some(hash) => Ok(hash),
            None => {
                tracing::error!(
                    "Failed to resolve remote branch in the cargo registry index repository"
                );
                Ok(INVALID_COMMIT_HASH.to_owned())
            }
        }
    }

    fn read_new_crates(
        &self,
        indicator: &CancellationToken,
        new_head_hash: &str,
        prev_head_hash: &str,
    ) -> io::Result<Vec<(String, CargoRegistryCrate)>> {
        let Some(current_head_tree) = self.resolve_tree_object(new_head_hash)? else {
            tracing::error!(
                "Git revision `{new_head_hash}^{{tree}}` cannot be resolved to any object id"
            );
            return Ok(Vec::new());
        };

        let filter = match self.resolve_tree_object(prev_head_hash)? {
            Some(prev_head_tree) => self.changed_files_filter(&prev_head_tree, &current_head_tree),
            None => IndexFileFilter::All,
        };

        let output = self.git(&["ls-tree", "-r", "-z", &current_head_tree])?;
        let mut files = Vec::new();
        for entry in output.stdout.split(|&b| b == 0) {
            if entry.is_empty() {
                continue;
            }
            let (object_type, object_id, path) = parse_ls_tree_entry(entry)?;
            if object_type != "blob" || !filter.includes(path) {
                continue;
            }
            // Ignore paths starting with dot (e.g. .github/) and config.json.
            if path.starts_with('.') || path == "config.json" {
                continue;
            }

            check_canceled(indicator);

            let name = path.rsplit('/').next().unwrap_or(path);
            files.push((object_id.to_owned(), name.to_owned()));
        }

        self.read_crate_files(indicator, &files)
    }

    /// The paths changed between two trees; deleted files have no new path, so they don't
    /// match anything.
    fn changed_files_filter(&self, prev_tree: &str, current_tree: &str) -> IndexFileFilter {
        let output = match self.git(&[
            "diff-tree",
            "-r",
            "-z",
            "--no-renames",
            "--name-status",
            prev_tree,
            current_tree,
        ]) {
            Ok(output) => output,
            Err(e) => {
                tracing::error!("Failed to calculate diff due to Git error: {e}");
                return IndexFileFilter::All;
            }
        };
        let mut changes = 0;
        let mut new_paths = FxHashSet::default();
        let mut fields = output
            .stdout
            .split(|&b| b == 0)
            .map(String::from_utf8_lossy);
        while let Some(status) = fields.next() {
            if status.is_empty() {
                continue;
            }
            let path = fields.next().unwrap_or_default();
            changes += 1;
            match status.as_bytes()[0] {
                b'D' => {}
                b'R' | b'C' => {
                    new_paths.insert(fields.next().unwrap_or_default().into_owned());
                }
                _ => {
                    new_paths.insert(path.into_owned());
                }
            }
        }
        if changes == 0 {
            IndexFileFilter::All
        } else {
            IndexFileFilter::Paths(new_paths)
        }
    }

    /// Reads and parses the crate files `(object id, crate name)`, splitting large batches
    /// between several `git cat-file` processes.
    fn read_crate_files(
        &self,
        indicator: &CancellationToken,
        files: &[(String, String)],
    ) -> io::Result<Vec<(String, CargoRegistryCrate)>> {
        let jobs = thread::available_parallelism()
            .map_or(1, |it| it.get())
            .min(MAX_GIT_READ_JOBS)
            .min(files.len().div_ceil(MIN_FILES_PER_GIT_READ_JOB))
            .max(1);
        let git_dir = &self.cargo_registry_index_path;
        if jobs == 1 {
            return read_crate_files_batch(git_dir, indicator, files);
        }
        let chunk_size = files.len().div_ceil(jobs);
        let results: Vec<_> = thread::scope(|scope| {
            let handles: Vec<_> = files
                .chunks(chunk_size)
                .map(|chunk| scope.spawn(move || read_crate_files_batch(git_dir, indicator, chunk)))
                .collect();
            handles
                .into_iter()
                .map(|handle| {
                    handle
                        .join()
                        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
                })
                .collect()
        });
        let mut crates = Vec::with_capacity(files.len());
        for result in results {
            crates.extend(result?);
        }
        Ok(crates)
    }

    fn resolve_tree_object(&self, hash: &str) -> io::Result<Option<String>> {
        let tree = self.rev_parse(&format!("{hash}^{{tree}}"))?;
        if tree.is_none() && hash != INVALID_COMMIT_HASH {
            tracing::warn!("Missing git object `{hash}^{{tree}}`");
        }
        Ok(tree)
    }

    /// Resolves a revision to an object id, `None` if it doesn't name an existing object.
    fn rev_parse(&self, revision: &str) -> io::Result<Option<String>> {
        let output = self
            .git_command(&["rev-parse", "--verify", "--quiet", revision])
            .output()?;
        match output.status.code() {
            Some(0) => Ok(Some(
                String::from_utf8_lossy(&output.stdout).trim().to_owned(),
            )),
            Some(1) => Ok(None),
            _ => Err(git_error(&["rev-parse", revision], &output)),
        }
    }

    fn git(&self, args: &[&str]) -> io::Result<Output> {
        let output = self.git_command(args).output()?;
        if !output.status.success() {
            return Err(git_error(args, &output));
        }
        Ok(output)
    }

    fn git_command(&self, args: &[&str]) -> Command {
        git_command(&self.cargo_registry_index_path, args)
    }
}

#[allow(
    clippy::disallowed_methods,
    reason = "git runs synchronously on the background task thread"
)]
/// Reads and parses the crate files `(object id, crate name)` with `git cat-file --batch`.
fn read_crate_files_batch(
    git_dir: &Path,
    indicator: &CancellationToken,
    files: &[(String, String)],
) -> io::Result<Vec<(String, CargoRegistryCrate)>> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let mut child = git_command(git_dir, &["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(io::Error::other(
            "cannot access the pipes of `git cat-file`",
        ));
    };
    let result = thread::scope(|scope| {
        scope.spawn(move || {
            let mut stdin = BufWriter::new(stdin);
            for (object_id, _) in files {
                if writeln!(stdin, "{object_id}").is_err() {
                    return;
                }
            }
            let _ = stdin.flush();
        });
        let result = read_batch(&mut BufReader::new(stdout), files, indicator);
        if !matches!(result, Ok(Some(_))) {
            // Unblocks the writer thread.
            let _ = child.kill();
        }
        result
    });
    let _ = child.wait();
    match result? {
        Some(crates) => Ok(crates),
        None => {
            check_canceled(indicator);
            Ok(Vec::new())
        }
    }
}

#[allow(
    clippy::disallowed_methods,
    reason = "git runs synchronously on the background task thread"
)]
fn git_command(git_dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command
        .arg("--git-dir")
        .arg(git_dir)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null());
    command
}

fn git_error(args: &[&str], output: &Output) -> io::Error {
    io::Error::other(format!(
        "`git {}` failed with {}: {}",
        args.join(" "),
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}

/// Parses `<mode> SP <type> SP <object> TAB <path>`.
fn parse_ls_tree_entry(entry: &[u8]) -> io::Result<(&str, &str, &str)> {
    let entry = std::str::from_utf8(entry).map_err(invalid_data)?;
    let malformed = || invalid_data(format!("malformed `git ls-tree` entry `{entry}`"));
    let (info, path) = entry.split_once('\t').ok_or_else(malformed)?;
    let mut info = info.split(' ');
    let (Some(_mode), Some(object_type), Some(object_id), None) =
        (info.next(), info.next(), info.next(), info.next())
    else {
        return Err(malformed());
    };
    Ok((object_type, object_id, path))
}

/// Reads the output of `git cat-file --batch` for `files`, `None` if cancelled.
fn read_batch(
    reader: &mut impl BufRead,
    files: &[(String, String)],
    indicator: &CancellationToken,
) -> io::Result<Option<Vec<(String, CargoRegistryCrate)>>> {
    let mut crates = Vec::with_capacity(files.len());
    let mut header = String::new();
    for (_, name) in files {
        if indicator.is_cancelled() {
            return Ok(None);
        }
        header.clear();
        if reader.read_line(&mut header)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let size = parse_batch_header(header.trim_end_matches('\n'))?;
        let mut content = vec![0; size];
        reader.read_exact(&mut content)?;
        let mut terminator = [0];
        reader.read_exact(&mut terminator)?;
        crates.push((name.clone(), parse_crate_file(name, &content)));
    }
    Ok(Some(crates))
}

/// Parses `<object> SP <type> SP <size>` or `<object> SP missing`, returning the size.
fn parse_batch_header(header: &str) -> io::Result<usize> {
    let parts: Vec<&str> = header.split(' ').collect();
    match parts[..] {
        [_, _, size] => size
            .parse()
            .map_err(|_| invalid_data(format!("malformed `git cat-file` header `{header}`"))),
        [object_id, "missing"] => Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("Missing unknown {object_id}"),
        )),
        _ => Err(invalid_data(format!(
            "unexpected `git cat-file` header `{header}`"
        ))),
    }
}

fn parse_crate_file(name: &str, content: &[u8]) -> CargoRegistryCrate {
    let text = String::from_utf8_lossy(content);
    let mut versions = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        match crate_from_json(line) {
            Ok(version) => versions.push(version),
            Err(e) => tracing::warn!("Failed to parse JSON for crate {name}, line {line}: {e}"),
        }
    }
    CargoRegistryCrate { versions }
}

impl RsTask for CratesLocalIndexUpdateTask {
    fn title(&self) -> String {
        rover_base::bundle::RsBundle::message("progress.title.loading.cargo.registry.index", &[])
    }

    fn run(&mut self, indicator: &CancellationToken) {
        if !self.cargo_registry_index_path.is_dir() {
            tracing::warn!(
                "Repository not found: {}",
                self.cargo_registry_index_path.display()
            );
            (self.on_error)(InternalError::NoCargoIndex {
                path: self.cargo_registry_index_path.clone(),
            });
            return;
        }

        let update = match self.read_update(indicator) {
            Ok(Some(update)) => update,
            Ok(None) => return,
            Err(e) => {
                (self.on_error)(InternalError::RepoReadError {
                    path: self.cargo_registry_index_path.clone(),
                    message: e.to_string(),
                });
                tracing::warn!("{e}");
                return;
            }
        };

        if !update.updated_crates.is_empty()
            && let Err(e) = (self.write_crates_update)(&update)
        {
            tracing::warn!("{e}");
            (self.on_error)(InternalError::PersistentHashMapWriteError {
                message: e.to_string(),
            });
        }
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
        write_len(out, value.versions.len())?;
        for version in &value.versions {
            write_utf(out, &version.version)?;
            out.write_all(&[u8::from(version.is_yanked)])?;

            write_len(out, version.features.len())?;
            for feature in &version.features {
                write_utf(out, feature)?;
            }
        }
        Ok(())
    }

    fn read(inp: &mut dyn Read) -> io::Result<CargoRegistryCrate> {
        let mut versions = Vec::new();
        let versions_size = read_i32(inp)?;
        for _ in 0..versions_size {
            let version = read_utf(inp)?;
            let yanked = read_u8(inp)? != 0;

            let mut features = Vec::new();
            let features_size = read_i32(inp)?;
            for _ in 0..features_size {
                features.push(read_utf(inp)?);
            }
            versions.push(CargoRegistryCrateVersion {
                version,
                is_yanked: yanked,
                features,
            });
        }
        Ok(CargoRegistryCrate { versions })
    }

    /// Reads past a crate written by [`CrateExternalizer::save`].
    fn skip(inp: &mut dyn Read) -> io::Result<()> {
        for _ in 0..read_i32(inp)? {
            skip_utf(inp)?;
            read_u8(inp)?;
            for _ in 0..read_i32(inp)? {
                skip_utf(inp)?;
            }
        }
        Ok(())
    }
}

fn invalid_data(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

fn read_u8(inp: &mut dyn Read) -> io::Result<u8> {
    let mut byte = [0];
    inp.read_exact(&mut byte)?;
    Ok(byte[0])
}

fn read_i32(inp: &mut dyn Read) -> io::Result<i32> {
    let mut bytes = [0; 4];
    inp.read_exact(&mut bytes)?;
    Ok(i32::from_be_bytes(bytes))
}

fn write_i32(out: &mut dyn Write, value: i32) -> io::Result<()> {
    out.write_all(&value.to_be_bytes())
}

fn write_len(out: &mut dyn Write, len: usize) -> io::Result<()> {
    let len = i32::try_from(len)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "collection is too large"))?;
    write_i32(out, len)
}

/// Writes a string like `DataOutput.writeUTF`: a big-endian `u16` byte length followed by the
/// modified UTF-8 encoding of its UTF-16 code units.
fn write_utf(out: &mut dyn Write, value: &str) -> io::Result<()> {
    let mut bytes = Vec::with_capacity(value.len());
    for unit in value.encode_utf16() {
        match unit {
            0x0001..=0x007F => bytes.push(unit as u8),
            0x0000 | 0x0080..=0x07FF => {
                bytes.push(0xC0 | (unit >> 6) as u8);
                bytes.push(0x80 | (unit & 0x3F) as u8);
            }
            _ => {
                bytes.push(0xE0 | (unit >> 12) as u8);
                bytes.push(0x80 | ((unit >> 6) & 0x3F) as u8);
                bytes.push(0x80 | (unit & 0x3F) as u8);
            }
        }
    }
    let len = u16::try_from(bytes.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("encoded string too long: {} bytes", bytes.len()),
        )
    })?;
    out.write_all(&len.to_be_bytes())?;
    out.write_all(&bytes)
}

/// Reads past a string written by [`write_utf`].
fn skip_utf(inp: &mut dyn Read) -> io::Result<()> {
    let mut len = [0; 2];
    inp.read_exact(&mut len)?;
    let len = u64::from(u16::from_be_bytes(len));
    if io::copy(&mut inp.take(len), &mut io::sink())? != len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(())
}

/// Reads a string written by [`write_utf`], like `DataInput.readUTF`.
fn read_utf(inp: &mut dyn Read) -> io::Result<String> {
    let mut len = [0; 2];
    inp.read_exact(&mut len)?;
    let mut bytes = vec![0; usize::from(u16::from_be_bytes(len))];
    inp.read_exact(&mut bytes)?;
    if bytes.is_ascii() {
        return String::from_utf8(bytes).map_err(invalid_data);
    }

    let malformed = || invalid_data("malformed modified UTF-8 input");
    let continuation = |index: usize| match bytes.get(index) {
        Some(&byte) if byte & 0xC0 == 0x80 => Ok(u16::from(byte & 0x3F)),
        _ => Err(malformed()),
    };
    let mut units = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let first = u16::from(bytes[index]);
        match first >> 4 {
            0..=7 => {
                units.push(first);
                index += 1;
            }
            12 | 13 => {
                units.push(((first & 0x1F) << 6) | continuation(index + 1)?);
                index += 2;
            }
            14 => {
                units.push(
                    ((first & 0x0F) << 12)
                        | (continuation(index + 1)? << 6)
                        | continuation(index + 2)?,
                );
                index += 3;
            }
            _ => return Err(malformed()),
        }
    }
    String::from_utf16(&units).map_err(invalid_data)
}

/// A line of a crate file in the cargo registry index.
///
/// Only the feature names are needed, so their dependencies are skipped.
#[derive(Debug, Deserialize)]
pub struct ParsedVersion<'a> {
    #[serde(borrow)]
    pub name: Cow<'a, str>,
    #[serde(borrow)]
    pub vers: Cow<'a, str>,
    pub yanked: bool,
    pub features: FxHashMap<String, IgnoredAny>,
}

fn crate_from_json(json: &str) -> serde_json::Result<CargoRegistryCrateVersion> {
    let parsed_version: ParsedVersion<'_> = serde_json::from_str(json)?;
    Ok(CargoRegistryCrateVersion {
        version: parsed_version.vers.into_owned(),
        is_yanked: parsed_version.yanked,
        features: parsed_version.features.into_keys().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(version: &str, is_yanked: bool, features: &[&str]) -> CargoRegistryCrateVersion {
        CargoRegistryCrateVersion {
            version: version.to_owned(),
            is_yanked,
            features: features.iter().map(|it| (*it).to_owned()).collect(),
        }
    }

    #[test]
    fn utf_matches_java_encoding() {
        let mut out = Vec::new();
        write_utf(&mut out, "a\0é😀").unwrap();
        assert_eq!(
            out,
            [
                0, 11, b'a', 0xC0, 0x80, 0xC3, 0xA9, 0xED, 0xA0, 0xBD, 0xED, 0xB8, 0x80
            ]
        );
        assert_eq!(read_utf(&mut out.as_slice()).unwrap(), "a\0é😀");
    }

    #[test]
    fn utf_rejects_malformed_input() {
        assert!(read_utf(&mut [0, 1, 0xC3].as_slice()).is_err());
        assert!(read_utf(&mut [0, 1, 0xFF].as_slice()).is_err());
    }

    #[test]
    fn crate_externalizer_round_trip() {
        let crate_ = CargoRegistryCrate {
            versions: vec![
                version("0.1.0", false, &[]),
                version("1.0.0", true, &["std", "derive"]),
            ],
        };
        let mut out = Vec::new();
        CrateExternalizer::save(&mut out, &crate_).unwrap();
        assert_eq!(
            CrateExternalizer::read(&mut out.as_slice()).unwrap(),
            crate_
        );
    }

    #[test]
    fn persistent_crates_map_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index/crates");
        let map = PersistentCratesMap::open(&path, 1).unwrap();
        map.put("serde", &CargoRegistryCrate::of(&["1.0.0"]))
            .unwrap();
        map.close().unwrap();
        assert!(map.get("serde").is_err());

        let map = PersistentCratesMap::open(&path, 1).unwrap();
        assert_eq!(
            map.get("serde").unwrap(),
            Some(CargoRegistryCrate::of(&["1.0.0"]))
        );
        assert_eq!(map.get("rand").unwrap(), None);
        map.close().unwrap();

        assert!(PersistentCratesMap::open(&path, 2).is_err());
        let mut cleaned = false;
        let map = PersistentCratesMap::open_clean_or_reset_broken(&path, 2, || {
            cleaned = true;
            fs::remove_file(&path)
        })
        .unwrap();
        assert!(cleaned);
        assert_eq!(map.get("serde").unwrap(), None);
    }

    #[test]
    fn persistent_crates_map_reads_crates_on_demand() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("crates");
        let serde = CargoRegistryCrate {
            versions: vec![version("1.0.0", false, &["std", "dérive"])],
        };
        let map = PersistentCratesMap::open(&path, 1).unwrap();
        map.put("serde", &serde).unwrap();
        map.put("rand", &CargoRegistryCrate::of(&["0.8.0"]))
            .unwrap();
        map.force().unwrap();
        assert!(map.contents.read().pending.is_empty());
        assert_eq!(map.get("serde").unwrap(), Some(serde.clone()));

        map.put("rand", &CargoRegistryCrate::of(&["0.9.0"]))
            .unwrap();
        map.put("tokio", &CargoRegistryCrate::of(&["1.0.0"]))
            .unwrap();
        assert_eq!(
            map.get("rand").unwrap(),
            Some(CargoRegistryCrate::of(&["0.9.0"]))
        );
        let mut names = Vec::new();
        map.process_keys(|name| names.push(name.to_owned())).unwrap();
        names.sort();
        assert_eq!(names, ["rand", "serde", "tokio"]);
        map.close().unwrap();

        let map = PersistentCratesMap::open(&path, 1).unwrap();
        assert_eq!(map.contents.read().stored.len(), 3);
        assert_eq!(map.get("serde").unwrap(), Some(serde));
        assert_eq!(
            map.get("rand").unwrap(),
            Some(CargoRegistryCrate::of(&["0.9.0"]))
        );
        assert_eq!(
            map.get("tokio").unwrap(),
            Some(CargoRegistryCrate::of(&["1.0.0"]))
        );
        map.close().unwrap();

        let mut truncated = fs::read(&path).unwrap();
        truncated.pop();
        fs::write(&path, &truncated).unwrap();
        assert!(PersistentCratesMap::open(&path, 1).is_err());
    }

    #[test]
    fn parse_crate_file_skips_blank_and_broken_lines() {
        let content =
            br#"{"name":"foo","vers":"0.1.0","yanked":false,"features":{"std":[]},"cksum":"x"}

not json
{"name":"foo","vers":"0.2.0","yanked":true,"features":{}}
"#;
        assert_eq!(
            parse_crate_file("foo", content),
            CargoRegistryCrate {
                versions: vec![
                    version("0.1.0", false, &["std"]),
                    version("0.2.0", true, &[])
                ],
            }
        );
    }

    #[test]
    fn parse_batch_headers() {
        assert_eq!(parse_batch_header("abc blob 42").unwrap(), 42);
        assert_eq!(
            parse_batch_header("abc missing").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert!(parse_batch_header("abc blob").is_err());
    }

    #[allow(clippy::disallowed_methods, reason = "test setup")]
    fn run_git(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(dir)
            .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn write(dir: &Path, path: &str, text: &str) {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn crate_line(name: &str, vers: &str) -> String {
        format!(r#"{{"name":"{name}","vers":"{vers}","yanked":false,"features":{{}}}}"#)
    }

    fn commit(dir: &Path) -> String {
        run_git(dir, &["add", "-A"]);
        run_git(dir, &["commit", "-q", "-m", "update"]);
        run_git(dir, &["update-ref", "refs/remotes/origin/HEAD", "HEAD"]);
        run_git(dir, &["rev-parse", "HEAD"])
    }

    fn run_update(
        git_dir: &Path,
        indexed_commit_hash: &str,
    ) -> (Vec<CratesUpdate>, Vec<InternalError>) {
        let updates = Arc::new(Mutex::new(Vec::new()));
        let errors = Arc::new(Mutex::new(Vec::new()));
        let indexed_commit_hash = indexed_commit_hash.to_owned();
        let mut task = CratesLocalIndexUpdateTask {
            cargo_registry_index_path: git_dir.to_owned(),
            indexed_commit_hash_getter: Box::new(move || indexed_commit_hash.clone()),
            write_crates_update: Box::new({
                let updates = updates.clone();
                move |update| {
                    updates.lock().push(update.clone());
                    Ok(())
                }
            }),
            on_error: Box::new({
                let errors = errors.clone();
                move |err| errors.lock().push(err)
            }),
            on_finish: None,
        };
        task.run(&CancellationToken::never());
        let updates = updates.lock().clone();
        let errors = errors.lock().clone();
        (updates, errors)
    }

    #[test]
    fn update_task_reads_changed_crates() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        run_git(repo, &["init", "-q"]);
        write(repo, "config.json", "{}");
        write(repo, ".github/workflow", "x");
        write(repo, "se/rd/serde", &crate_line("serde", "1.0.0"));
        write(
            repo,
            "3/f/foo",
            &format!(
                "{}\n{}\n",
                crate_line("foo", "0.1.0"),
                crate_line("foo", "0.2.0")
            ),
        );
        let first = commit(repo);
        let git_dir = repo.join(".git");

        let (updates, errors) = run_update(&git_dir, INVALID_COMMIT_HASH);
        assert_eq!(errors, []);
        let [update] = &updates[..] else {
            panic!("{updates:?}");
        };
        assert_eq!(update.new_head_hash, first);
        let mut crates = update.updated_crates.clone();
        crates.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            crates,
            [
                (
                    "foo".to_owned(),
                    CargoRegistryCrate::of(&["0.1.0", "0.2.0"])
                ),
                ("serde".to_owned(), CargoRegistryCrate::of(&["1.0.0"])),
            ]
        );

        let (updates, errors) = run_update(&git_dir, &first);
        assert_eq!((updates, errors), (vec![], vec![]));

        write(
            repo,
            "se/rd/serde",
            &format!(
                "{}\n{}",
                crate_line("serde", "1.0.0"),
                crate_line("serde", "1.0.1")
            ),
        );
        fs::remove_file(repo.join("3/f/foo")).unwrap();
        let second = commit(repo);
        let (updates, errors) = run_update(&git_dir, &first);
        assert_eq!(errors, []);
        assert_eq!(
            updates,
            [CratesUpdate {
                updated_crates: vec![(
                    "serde".to_owned(),
                    CargoRegistryCrate::of(&["1.0.0", "1.0.1"])
                )],
                new_head_hash: second,
            }]
        );
    }

    #[test]
    fn update_task_reports_missing_repository() {
        let dir = tempfile::tempdir().unwrap();
        let git_dir = dir.path().join("missing/.git");
        let (updates, errors) = run_update(&git_dir, INVALID_COMMIT_HASH);
        assert_eq!(updates, []);
        assert_eq!(errors, [InternalError::NoCargoIndex { path: git_dir }]);
    }
}
