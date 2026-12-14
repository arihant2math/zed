use std::cell::Cell;
use std::fmt;
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Once, Weak};

use parking_lot::{Mutex, RwLock, RwLockReadGuard};
use rayon::prelude::*;
use rover_base::cancel::{
    CancellationSource, CancellationToken, Cancelled, check_canceled, with_cancellation_token,
};
use rover_base::ids::{FileId, IndexId, StubId, TreeId};
use rover_base::mod_tracker::Revision;
use rover_base::text::{LineIndex, TextRange, TextSize};
use rover_base::vfs::{Vfs, VfsError, VfsListenerId, VfsPath};
use rover_cargo::project::model::{CargoEventListener, CargoProject, CargoProjectsService};
use rover_syntax::parser::{Parse, RsFile, parse_file};
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::SyntaxNode;
use rover_syntax::text_edit::{TextEdit, TextEditError};
use rover_syntax::toml_syntax::TomlFile;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::cache::{CacheConfig, CacheKey, CacheNs, CacheStorage, Deps, RelocationShift};
use crate::edit::text_diff;
use crate::events::{
    CargoProjectsChanged, DumbModeChanged, EventBus, FilesChanged, RustPsiChanged,
    RustStructureChanged,
};
use crate::files::{FileData, FileKind, FileStore, PersistentSyntaxCache};
use crate::index::{
    ErasedFileIndexer, FileBasedIndex, FileContent, GlobalSearchScope, IndexEntry, IndexKeyCodec,
    IndexNotReady, IndexScope, IndexSink, IndexStorage, IndexValueCodec, SourceRootKind, StubIndex,
    erase_file_indexer,
};
use crate::macro_overlay::MacroExpansionOverlay;
use crate::preserved::{PreservedKey, Rebind};
use crate::relocate::{Relocate, TreeRelocation};
use crate::revision::DbRevisions;
use crate::services::ServiceRegistry;
use crate::stubs::{
    PersistentStubCache, PrebuiltStubsFn, SharedStubCache, StubBuilderFn, StubTree,
};

/// Decides whether a change of a Rust file may affect name resolution or type inference.
/// Receives the file, its tree before the change (`None` for new files), its tree after the
/// change and the edits that were applied, in order. Registered by `RsPsiManager`, which
/// answers [`StructureChange::Local`] for edits strictly inside function bodies.
pub type StructureChangeClassifier =
    dyn Fn(FileId, Option<&SyntaxNode>, &SyntaxNode, &[TextEdit]) -> StructureChange + Send + Sync;

/// What a change of a Rust file may affect, the verdict of a [`StructureChangeClassifier`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StructureChange {
    /// A Rust structure modification: name resolution or type inference may change anywhere.
    Structural,
    /// Only the values computed for the changed nodes and for the nodes inside `scopes` may
    /// change. The scopes are ranges of the old tree, the bodies of the functions whose local
    /// items changed, which are visible in the whole body but nowhere else.
    Local { scopes: Vec<TextRange> },
}

impl StructureChange {
    /// A change local to the changed nodes.
    pub const LOCAL: StructureChange = StructureChange::Local { scopes: Vec::new() };

    pub fn is_structural(&self) -> bool {
        matches!(self, StructureChange::Structural)
    }
}

impl From<bool> for StructureChange {
    fn from(is_structural: bool) -> StructureChange {
        if is_structural {
            StructureChange::Structural
        } else {
            StructureChange::LOCAL
        }
    }
}

/// Decides whether a file belongs to the workspace or to a library.
pub type SourceRootClassifier = dyn Fn(FileId, &VfsPath) -> SourceRootKind + Send + Sync;

/// Decides whether a Rust structure modification of a file is a change of the workspace only,
/// given the file and its source root. Runs inside the write transaction, so it must not read
/// the files of the database.
pub type WorkspaceFileClassifier = dyn Fn(FileId, SourceRootKind) -> bool + Send + Sync;

/// Produces the stub index entries of a file from its stub tree, `StubIndexing.kt`.
pub type StubIndexer = dyn Fn(FileId, &StubTree, &mut IndexSink) + Send + Sync;

#[derive(Debug, Clone)]
enum FileOp {
    SetText { path: VfsPath, text: Arc<str> },
    Edit { file_id: FileId, edit: TextEdit },
    CreateDirectory { path: VfsPath },
    Delete { path: VfsPath },
    RemoveOverlay { path: VfsPath },
    Reload { path: VfsPath },
}

/// A batch of modifications applied atomically by [`RoverDb::apply_change`].
#[derive(Debug, Clone, Default)]
pub struct Change {
    ops: Vec<FileOp>,
    rust_structure_changed: bool,
    cargo_changed: bool,
    drop_caches: bool,
}

impl Change {
    pub fn new() -> Change {
        Change::default()
    }

    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
            && !self.rust_structure_changed
            && !self.cargo_changed
            && !self.drop_caches
    }

    /// Sets the text of a file, creating it if needed. Local files get an unsaved buffer
    /// overlay; in-memory and macro expansion files are written.
    pub fn set_file_text(&mut self, path: VfsPath, text: impl Into<Arc<str>>) -> &mut Change {
        self.ops.push(FileOp::SetText {
            path,
            text: text.into(),
        });
        self
    }

    /// Applies `edit` to the text `file_id` has at this point of the change.
    pub fn edit_file(&mut self, file_id: FileId, edit: TextEdit) -> &mut Change {
        self.ops.push(FileOp::Edit { file_id, edit });
        self
    }

    /// Creates a directory together with its missing ancestors.
    pub fn create_directory(&mut self, path: VfsPath) -> &mut Change {
        self.ops.push(FileOp::CreateDirectory { path });
        self
    }

    /// Deletes a file or a directory with all its contents.
    pub fn delete_file(&mut self, path: VfsPath) -> &mut Change {
        self.ops.push(FileOp::Delete { path });
        self
    }

    /// Drops the unsaved buffer of a local file, revealing its contents on disk.
    pub fn remove_overlay(&mut self, path: VfsPath) -> &mut Change {
        self.ops.push(FileOp::RemoveOverlay { path });
        self
    }

    /// Re-reads a file or directory from the VFS, e.g. after it changed on disk or to index it
    /// for the first time.
    pub fn reload_file(&mut self, path: VfsPath) -> &mut Change {
        self.ops.push(FileOp::Reload { path });
        self
    }

    /// Creates or replaces the macro expansion file at `path` (relative to the expansion root).
    pub fn write_macro_expansion(&mut self, path: &str, text: impl Into<Arc<str>>) -> &mut Change {
        self.set_file_text(MacroExpansionOverlay::vfs_path(path), text)
    }

    /// Deletes the macro expansion file or directory at `path`.
    pub fn delete_macro_expansion(&mut self, path: &str) -> &mut Change {
        self.delete_file(MacroExpansionOverlay::vfs_path(path))
    }

    /// Bumps the Rust structure revisions without a file change, the equivalent of
    /// `incRustStructureModificationCount()`.
    pub fn bump_rust_structure(&mut self) -> &mut Change {
        self.rust_structure_changed = true;
        self
    }

    pub fn bump_cargo(&mut self) -> &mut Change {
        self.cargo_changed = true;
        self
    }

    /// Drops all cached values, the equivalent of `PsiManager.dropPsiCaches()`.
    pub fn drop_caches(&mut self) -> &mut Change {
        self.drop_caches = true;
        self
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ChangeError {
    #[error("unknown file {0:?}")]
    UnknownFile(FileId),
    #[error("unknown file {0}")]
    UnknownPath(VfsPath),
    #[error("invalid edit of {file_id:?}: {source}")]
    InvalidEdit {
        file_id: FileId,
        #[source]
        source: TextEditError,
    },
    #[error(transparent)]
    Vfs(#[from] VfsError),
}

/// The outcome of [`RoverDb::apply_change`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppliedChange {
    pub revision: Revision,
    pub changed_files: Vec<FileId>,
    pub deleted_files: Vec<FileId>,
    pub rust_structure_changed: bool,
}

#[derive(Clone, Default)]
struct Hooks {
    structure_classifier: Option<Arc<StructureChangeClassifier>>,
    source_root_classifier: Option<Arc<SourceRootClassifier>>,
    workspace_file_classifier: Option<Arc<WorkspaceFileClassifier>>,
    stub_builder: Option<Arc<StubBuilderFn>>,
    shared_stub_cache: Option<Arc<SharedStubCache>>,
    prebuilt_stubs: Option<Arc<PrebuiltStubsFn>>,
    persistent_stubs: Option<Arc<PersistentStubCache>>,
    stub_indexer: Option<Arc<StubIndexer>>,
    file_indexers: Vec<(IndexId, ErasedFileIndexer)>,
}

impl Hooks {
    fn source_root(&self, file_id: FileId, path: &VfsPath) -> SourceRootKind {
        if MacroExpansionOverlay::is_expansion_path(path) {
            return SourceRootKind::MacroExpansion;
        }
        match &self.source_root_classifier {
            Some(classifier) => classifier(file_id, path),
            None => SourceRootKind::Workspace,
        }
    }

    fn is_workspace_file(&self, file_id: FileId, source_root: SourceRootKind) -> bool {
        match &self.workspace_file_classifier {
            Some(classifier) => classifier(file_id, source_root),
            None => source_root == SourceRootKind::Workspace,
        }
    }
}

struct FileUpdate {
    file_id: FileId,
    /// `false` for files whose text is unchanged but that were not indexed yet.
    content_changed: bool,
    kind: FileKind,
    source_root: SourceRootKind,
    new: Option<Arc<FileData>>,
    structural: bool,
    /// Whether a change that is not structural moves syntax nodes, see
    /// [`DbRevisions::rust_structure_stamp`].
    moves_nodes: bool,
    /// How the nodes of the loaded tree moved, for a change that is not structural.
    relocation: Option<TreeRelocation>,
    entries: Vec<IndexEntry>,
}

#[derive(Default)]
struct PendingEvents {
    files: FilesChanged,
    psi: Vec<RustPsiChanged>,
    structure: Vec<RustStructureChanged>,
}

thread_local! {
    /// The number of snapshots held or borrowed by the current thread.
    static SNAPSHOT_DEPTH: Cell<u32> = const { Cell::new(0) };
}

struct SnapshotDepthGuard;

impl SnapshotDepthGuard {
    fn enter() -> SnapshotDepthGuard {
        SNAPSHOT_DEPTH.with(|depth| depth.set(depth.get() + 1));
        SnapshotDepthGuard
    }
}

impl Drop for SnapshotDepthGuard {
    fn drop(&mut self) {
        SNAPSHOT_DEPTH.with(|depth| depth.set(depth.get() - 1));
    }
}

fn snapshot_depth() -> u32 {
    SNAPSHOT_DEPTH.with(Cell::get)
}

/// Installs a fresh cancellation source when a write transaction ends, also when it unwinds.
struct FreshSourceGuard<'a>(&'a Mutex<CancellationSource>);

impl Drop for FreshSourceGuard<'_> {
    fn drop(&mut self) {
        *self.0.lock() = CancellationSource::new();
    }
}

/// The number of threads of the Rayon pools of the engine. Idle Rayon workers spin looking for
/// work before they sleep, which costs more than the extra threads gain on hosts with many CPUs.
pub fn rayon_pool_threads() -> usize {
    std::thread::available_parallelism().map_or(1, |it| it.get().min(8))
}

/// Limits the global Rayon pool, used for work spawned outside of the engine's own pools, to
/// [`rayon_pool_threads`] threads. Has no effect if the global pool already runs.
fn init_global_rayon_pool() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let result = rayon::ThreadPoolBuilder::new()
            .num_threads(rayon_pool_threads())
            .thread_name(|index| format!("rover-rayon-{index}"))
            .build_global();
        if let Err(error) = result {
            tracing::debug!("the global Rayon pool is already initialized: {error}");
        }
    });
}

static INDEXING_POOL: LazyLock<Option<rayon::ThreadPool>> = LazyLock::new(|| {
    let threads = rayon_pool_threads();
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .thread_name(|index| format!("rover-indexing-{index}"))
        .build()
        .inspect_err(|error| tracing::warn!("failed to start the indexing pool: {error}"))
        .ok()
});

const MIN_PARALLEL_UPDATES: usize = 8;

/// The incremental query database: files, syntax trees, stubs, indices, cached values,
/// services and events of one project.
///
/// Reads happen through [`DbSnapshot`]s, writes through [`RoverDb::apply_change`]. A write
/// first cancels the token of all current snapshots, then waits until they are dropped.
pub struct RoverDb {
    vfs: Arc<Vfs>,
    vfs_listener: VfsListenerId,
    vfs_changes: Arc<Mutex<Vec<FileId>>>,
    revisions: DbRevisions,
    files: FileStore,
    caches: CacheStorage,
    index: IndexStorage,
    events: EventBus,
    services: ServiceRegistry,
    macro_overlay: MacroExpansionOverlay,
    hooks: RwLock<Hooks>,
    dumb_mode: AtomicBool,
    epoch: RwLock<()>,
    writer: Mutex<()>,
    cancel_source: Mutex<CancellationSource>,
    /// Declared last so that it is dropped after everything else.
    _release_memory: ReleaseFreedMemoryOnDrop,
}

/// Returns the heap memory freed by the database to the operating system.
///
/// The allocations of a database are spread over the malloc arenas of all threads that worked
/// on it. Glibc only unmaps the free memory at the top of an arena on its own, so a process that
/// creates and drops many databases would otherwise keep growing.
struct ReleaseFreedMemoryOnDrop;

impl Drop for ReleaseFreedMemoryOnDrop {
    fn drop(&mut self) {
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        {
            unsafe extern "C" {
                fn malloc_trim(pad: usize) -> std::ffi::c_int;
            }
            // SAFETY: `malloc_trim` only releases free memory of the allocator.
            unsafe {
                malloc_trim(0);
            }
        }
    }
}

impl Default for RoverDb {
    fn default() -> RoverDb {
        RoverDb::new()
    }
}

impl RoverDb {
    pub fn new() -> RoverDb {
        RoverDb::with_vfs(Arc::new(Vfs::new()))
    }

    pub fn with_vfs(vfs: Arc<Vfs>) -> RoverDb {
        init_global_rayon_pool();
        let vfs_changes: Arc<Mutex<Vec<FileId>>> = Arc::default();
        let vfs_listener = vfs.subscribe_immediate({
            let vfs_changes = vfs_changes.clone();
            move |events| {
                vfs_changes
                    .lock()
                    .extend(events.iter().map(|event| event.file_id))
            }
        });
        RoverDb {
            vfs,
            vfs_listener,
            vfs_changes,
            revisions: DbRevisions::new(),
            files: FileStore::new(),
            caches: CacheStorage::new(),
            index: IndexStorage::new(),
            events: EventBus::new(),
            services: ServiceRegistry::new(),
            macro_overlay: MacroExpansionOverlay::new(),
            hooks: RwLock::default(),
            dumb_mode: AtomicBool::new(false),
            epoch: RwLock::new(()),
            writer: Mutex::new(()),
            cancel_source: Mutex::new(CancellationSource::new()),
            _release_memory: ReleaseFreedMemoryOnDrop,
        }
    }

    pub fn vfs(&self) -> &Arc<Vfs> {
        &self.vfs
    }

    pub fn revisions(&self) -> &DbRevisions {
        &self.revisions
    }

    pub fn files(&self) -> &FileStore {
        &self.files
    }

    pub fn caches(&self) -> &CacheStorage {
        &self.caches
    }

    pub fn index(&self) -> &IndexStorage {
        &self.index
    }

    pub fn events(&self) -> &EventBus {
        &self.events
    }

    pub fn services(&self) -> &ServiceRegistry {
        &self.services
    }

    pub fn macro_overlay(&self) -> &MacroExpansionOverlay {
        &self.macro_overlay
    }

    // Concurrency

    /// Starts a read. In debug builds, panics if the current thread already holds or borrows
    /// a snapshot: parallel subtasks must borrow the parent's snapshot (see
    /// [`DbSnapshot::spawn`]), as re-acquiring the read lock deadlocks once a writer waits.
    pub fn snapshot(&self) -> DbSnapshot<'_> {
        let depth = snapshot_depth();
        debug_assert_eq!(
            depth, 0,
            "RoverDb::snapshot called on a thread that already holds a DbSnapshot; borrow it instead"
        );
        let guard = if depth == 0 {
            self.epoch.read()
        } else {
            self.epoch.read_recursive()
        };
        let token = self.cancel_source.lock().token();
        DbSnapshot {
            db: self,
            token,
            _depth: SnapshotDepthGuard::enter(),
            _guard: guard,
        }
    }

    /// A token cancelled by the next write.
    pub fn cancellation_token(&self) -> CancellationToken {
        self.cancel_source.lock().token()
    }

    fn assert_no_snapshot(&self) {
        assert_eq!(
            snapshot_depth(),
            0,
            "a write was started on a thread that holds a DbSnapshot"
        );
    }

    /// Runs `f` as a write transaction: cancels all readers, waits for them to finish, runs
    /// `f` and installs a fresh cancellation source.
    fn write<R>(&self, f: impl FnOnce() -> R) -> R {
        self.cancel_source.lock().cancel();
        let _epoch = self.epoch.write();
        let _fresh_source = FreshSourceGuard(&self.cancel_source);
        f()
    }

    /// Applies `change` atomically: either every operation is valid and applied, or nothing
    /// changes. Re-parses, re-stubs and re-indexes the changed files, bumps the revisions and
    /// emits events once readers may run again.
    pub fn apply_change(&self, change: Change) -> Result<AppliedChange, ChangeError> {
        self.assert_no_snapshot();
        let (applied, events, notifications) = {
            let _writer = self.writer.lock();
            let plan = self.plan(&change)?;
            if change.is_empty() && self.vfs_changes.lock().is_empty() {
                return Ok(AppliedChange {
                    revision: self.revisions.global_rev(),
                    ..AppliedChange::default()
                });
            }
            let ((applied, events), notifications) = self
                .vfs
                .with_deferred_notifications(|| self.write(|| self.commit(plan, &change)));
            (applied, events, notifications)
        };
        self.vfs.notify(notifications);
        self.emit_change_events(events);
        Ok(applied)
    }

    fn plan(&self, change: &Change) -> Result<Plan, ChangeError> {
        let mut plan = Plan::default();
        let mut current: FxHashMap<VfsPath, Option<Arc<str>>> = FxHashMap::default();
        let read = |current: &FxHashMap<VfsPath, Option<Arc<str>>>, path: &VfsPath| match current
            .get(path)
        {
            Some(text) => text.clone(),
            None => {
                let file_id = self.vfs.file_id(path)?;
                self.vfs.read_text(file_id).ok()
            }
        };
        for op in &change.ops {
            match op {
                FileOp::SetText { path, text } => {
                    if self
                        .vfs
                        .file_id(path)
                        .is_some_and(|file_id| self.vfs.is_directory(file_id))
                    {
                        return Err(VfsError::IsADirectory(path.clone()).into());
                    }
                    match read(&current, path) {
                        Some(base) => plan.record_edit(path, text_diff(&base, text)),
                        None => plan.forget_edits(path),
                    }
                    current.insert(path.clone(), Some(text.clone()));
                    plan.ops.push(PlannedOp::Write {
                        path: path.clone(),
                        text: text.clone(),
                    });
                }
                FileOp::Edit { file_id, edit } => {
                    let file_id = *file_id;
                    let path = self
                        .vfs
                        .path(file_id)
                        .ok_or(ChangeError::UnknownFile(file_id))?;
                    let base = read(&current, &path).ok_or(ChangeError::UnknownFile(file_id))?;
                    let text: Arc<str> = edit
                        .try_apply(&base)
                        .map_err(|source| ChangeError::InvalidEdit { file_id, source })?
                        .into();
                    plan.record_edit(&path, edit.clone());
                    current.insert(path.clone(), Some(text.clone()));
                    plan.ops.push(PlannedOp::Write { path, text });
                }
                FileOp::CreateDirectory { path } => {
                    plan.ops
                        .push(PlannedOp::CreateDirectory { path: path.clone() });
                }
                FileOp::Delete { path } => {
                    plan.forget_edits(path);
                    current.insert(path.clone(), None);
                    plan.ops.push(PlannedOp::Delete { path: path.clone() });
                }
                FileOp::RemoveOverlay { path } => {
                    plan.forget_edits(path);
                    current.remove(path);
                    plan.ops
                        .push(PlannedOp::RemoveOverlay { path: path.clone() });
                }
                FileOp::Reload { path } => {
                    plan.forget_edits(path);
                    current.remove(path);
                    plan.ops.push(PlannedOp::Reload { path: path.clone() });
                }
            }
        }
        Ok(plan)
    }

    fn commit(&self, plan: Plan, change: &Change) -> (AppliedChange, PendingEvents) {
        let mut candidates: Vec<FileId> = Vec::new();
        let mut reloads: Vec<VfsPath> = Vec::new();
        for op in plan.ops {
            if !matches!(op, PlannedOp::Reload { .. }) {
                self.reload(std::mem::take(&mut reloads), &mut candidates);
            }
            match op {
                PlannedOp::Write { path, text } => {
                    if path.is_local() {
                        self.vfs.set_overlay(&path, text);
                    } else if let Err(error) = self.vfs.write_file(&path, text) {
                        tracing::error!("failed to write {path}: {error}");
                    }
                }
                PlannedOp::CreateDirectory { path } => {
                    if let Err(error) = self.vfs.create_directory(&path) {
                        tracing::error!("failed to create {path}: {error}");
                    }
                }
                PlannedOp::Delete { path } => {
                    if let Err(error) = self.vfs.delete(&path) {
                        tracing::warn!("failed to delete {path}: {error}");
                    }
                }
                PlannedOp::RemoveOverlay { path } => self.vfs.remove_overlay(&path),
                PlannedOp::Reload { path } => reloads.push(path),
            }
        }
        self.reload(reloads, &mut candidates);
        candidates.append(&mut self.vfs_changes.lock());
        candidates.sort_unstable();
        candidates.dedup();

        let mut edits: FxHashMap<FileId, Vec<TextEdit>> = plan
            .edits
            .into_iter()
            .filter_map(|(path, edits)| Some((self.vfs.file_id(&path)?, edits)))
            .collect();
        let hooks = self.hooks.read().clone();
        let inputs: Vec<(FileId, Option<Vec<TextEdit>>)> = candidates
            .into_iter()
            .map(|file_id| (file_id, edits.remove(&file_id)))
            .collect();
        let compute = |(file_id, edits): (FileId, Option<Vec<TextEdit>>)| {
            self.compute_update(&hooks, file_id, edits)
        };
        let updates: Vec<FileUpdate> = match &*INDEXING_POOL {
            Some(pool) if inputs.len() >= MIN_PARALLEL_UPDATES => {
                pool.install(|| inputs.into_par_iter().filter_map(compute).collect())
            }
            _ => inputs.into_iter().filter_map(compute).collect(),
        };

        let revision = self.revisions.bump_global();
        let mut applied = AppliedChange {
            revision,
            ..AppliedChange::default()
        };
        let mut events = PendingEvents::default();
        let mut content_changed = false;
        // A change both removing and creating files is how renames and moves are expressed
        let has_created_files = updates.iter().any(|it| {
            it.content_changed && it.new.is_some() && self.files.get(it.file_id).is_none()
        });
        let moved: Vec<&FileUpdate> = updates
            .iter()
            .filter(|update| update.content_changed && update.moves_nodes)
            .collect();
        let moved_in_deps = moved
            .iter()
            .any(|update| !hooks.is_workspace_file(update.file_id, update.source_root));
        let moved: Vec<FileId> = moved.into_iter().map(|update| update.file_id).collect();
        for mut update in updates {
            let file_id = update.file_id;
            if !update.content_changed {
                if let Some(data) = &update.new {
                    self.files.insert(data.clone());
                    self.index.update_file_in(
                        file_id,
                        data.source_root(),
                        std::mem::take(&mut update.entries),
                    );
                    self.macro_overlay.file_written(file_id, data.path());
                }
                continue;
            }
            content_changed = true;
            match &update.relocation {
                Some(relocation) if !update.structural => {
                    // Relocated values may refer to nodes of other files, which stay valid
                    // only if their nodes did not move.
                    let only_moved = moved.iter().all(|it| *it == file_id);
                    let shift = RelocationShift {
                        content: revision
                            .0
                            .wrapping_sub(self.revisions.file_content_rev(file_id).0),
                        rust_layout: u64::from(only_moved && !moved.is_empty()),
                        deps_layout: u64::from(only_moved && moved_in_deps),
                    };
                    self.caches
                        .relocate_tree(&self.revisions, relocation, &shift);
                    self.caches.preserved().relocate_claims(
                        relocation,
                        self.revisions.file_content_rev(file_id),
                        revision,
                    );
                }
                _ => self.caches.drop_tree(TreeId::from_file(file_id)),
            }
            match &update.new {
                Some(data) => {
                    self.files.insert(data.clone());
                    self.index.update_file_in(
                        file_id,
                        data.source_root(),
                        std::mem::take(&mut update.entries),
                    );
                    self.macro_overlay.file_written(file_id, data.path());
                    self.macro_overlay.content_written(file_id);
                    applied.changed_files.push(file_id);
                }
                None => {
                    self.files.remove(file_id);
                    self.caches
                        .preserved()
                        .drop_tree(TreeId::from_file(file_id));
                    self.index.remove_file(file_id);
                    self.macro_overlay.file_deleted(file_id);
                    applied.deleted_files.push(file_id);
                }
            }
            self.revisions
                .record_file_change(file_id, revision, update.structural);
            if update.structural {
                // The removal of a file is also a change of its directory, which is not a file
                // of the workspace (unless it is a directory of macro expansions, which belongs
                // to no package)
                let is_package_directory_change = update.new.is_none()
                    && !has_created_files
                    && update.source_root != SourceRootKind::MacroExpansion;
                let in_workspace = !is_package_directory_change
                    && hooks.is_workspace_file(file_id, update.source_root);
                self.revisions.bump_rust_structure(in_workspace);
                applied.rust_structure_changed = true;
                events.structure.push(RustStructureChanged {
                    file: Some(file_id),
                    in_workspace,
                });
            }
            if update.kind == FileKind::Rust {
                events.psi.push(RustPsiChanged {
                    file: file_id,
                    is_structure_modification: update.structural,
                    moves_nodes: update.moves_nodes,
                    in_workspace: hooks.is_workspace_file(file_id, update.source_root),
                });
            }
        }
        if !moved.is_empty() {
            self.revisions.bump_layout(!moved_in_deps);
        }
        if content_changed || change.drop_caches {
            self.revisions.bump_psi();
        }
        if change.rust_structure_changed || change.drop_caches {
            self.revisions.bump_rust_structure(false);
            applied.rust_structure_changed = true;
            events.structure.push(RustStructureChanged {
                file: None,
                in_workspace: false,
            });
        }
        if change.cargo_changed {
            self.revisions.bump_cargo();
        }
        if change.drop_caches {
            self.caches.clear();
        }
        events.files = FilesChanged {
            changed: applied.changed_files.clone(),
            deleted: applied.deleted_files.clone(),
        };
        (applied, events)
    }

    /// Re-examines `paths` on disk and adds the files below them, on disk or already loaded,
    /// to `candidates`.
    fn reload(&self, paths: Vec<VfsPath>, candidates: &mut Vec<FileId>) {
        if paths.is_empty() {
            return;
        }
        let refreshed = self.vfs.refresh_many(&paths);
        candidates.extend(refreshed.into_iter().filter(|it| self.files.contains(*it)));
        let virtual_paths: Vec<&VfsPath> = paths.iter().filter(|it| !it.is_local()).collect();
        if !virtual_paths.is_empty() {
            candidates.extend(self.files.file_ids().into_iter().filter(|it| {
                self.vfs
                    .path(*it)
                    .is_some_and(|it| virtual_paths.iter().any(|path| it.starts_with(path)))
            }));
        }
        for path in &paths {
            let file_id = self.vfs.intern(path);
            self.collect_files(file_id, candidates);
        }
    }

    /// `file_id` if it is a file, otherwise all files below it.
    fn collect_files(&self, file_id: FileId, files: &mut Vec<FileId>) {
        if self.vfs.is_directory(file_id) {
            for child in self.vfs.children(file_id) {
                self.collect_files(child, files);
            }
        } else {
            files.push(file_id);
        }
    }

    fn compute_update(
        &self,
        hooks: &Hooks,
        file_id: FileId,
        edits: Option<Vec<TextEdit>>,
    ) -> Option<FileUpdate> {
        let path = self.vfs.path(file_id)?;
        let kind = FileKind::of(&path);
        let new_text = if self.vfs.exists(file_id) && !self.vfs.is_directory(file_id) {
            self.vfs.read_text(file_id).ok()
        } else {
            None
        };
        let old = self.files.get(file_id);
        let Some(text) = new_text else {
            let old = old?;
            return Some(FileUpdate {
                file_id,
                content_changed: true,
                kind,
                source_root: old.source_root(),
                new: None,
                structural: kind == FileKind::Rust,
                moves_nodes: false,
                relocation: None,
                entries: Vec::new(),
            });
        };
        let content_changed = old.as_ref().is_none_or(|old| *old.text() != text);
        if !content_changed && old.as_ref().is_some_and(|old| old.is_indexed()) {
            return None;
        }
        let source_root = hooks.source_root(file_id, &path);
        let data = FileData::new(file_id, path, source_root, text).mark_indexed();
        let mut new_tree = None;
        let mut relocation = None;
        let mut moves_nodes = false;
        let structural = match (&old, &hooks.structure_classifier) {
            _ if !content_changed || kind != FileKind::Rust => false,
            (None, _) | (_, None) => true,
            (Some(old), Some(classifier)) => {
                let old_tree = old
                    .loaded_rust_tree()
                    .unwrap_or_else(|| parse_file(old.text(), file_id).syntax_node());
                let parse = parse_file(data.text(), file_id);
                let edits = consistent_edits(old.text(), data.text(), edits);
                let change = classifier(file_id, Some(&old_tree), &parse.syntax_node(), &edits);
                let structural = change.is_structural();
                moves_nodes = !structural
                    && edits
                        .iter()
                        .flat_map(TextEdit::iter)
                        .any(|indel| indel.delete.len() != TextSize::of(indel.insert.as_str()));
                if old.is_ast_loaded() {
                    parse
                        .syntax_node()
                        .green()
                        .reuse_parsed_lazy_nodes(old_tree.green());
                    if let StructureChange::Local { scopes } = change {
                        relocation = Some(
                            TreeRelocation::new(
                                file_id,
                                old_tree,
                                old.text(),
                                parse.syntax_node(),
                                data.text(),
                            )
                            .with_invalidated_scopes(scopes),
                        );
                    }
                    data.set_rust_parse(parse);
                } else {
                    new_tree = Some(parse.syntax_node());
                }
                structural
            }
        };
        let entries = index_entries(hooks, &data, new_tree.as_ref());
        Some(FileUpdate {
            file_id,
            content_changed,
            kind,
            source_root,
            new: Some(Arc::new(data)),
            structural,
            moves_nodes,
            relocation,
            entries,
        })
    }

    fn emit_change_events(&self, events: PendingEvents) {
        if !events.files.changed.is_empty() || !events.files.deleted.is_empty() {
            self.events.emit(&events.files);
        }
        for event in &events.psi {
            self.events.emit(event);
        }
        for event in &events.structure {
            self.events.emit(event);
        }
    }

    /// Re-classifies, re-stubs and re-indexes every known file after an indexing hook changed.
    fn reindex_all(&self) {
        self.assert_no_snapshot();
        let _writer = self.writer.lock();
        if self.files.is_empty() {
            return;
        }
        self.write(|| {
            let hooks = self.hooks.read().clone();
            let files: Vec<Arc<FileData>> = self
                .files
                .file_ids()
                .into_iter()
                .filter_map(|file_id| self.files.get(file_id))
                .filter(|data| !data.is_ephemeral())
                .collect();
            let reindex = |old: Arc<FileData>| {
                let source_root = hooks.source_root(old.file_id(), old.path());
                let data = FileData::new(
                    old.file_id(),
                    old.path().clone(),
                    source_root,
                    old.text().clone(),
                );
                let entries = index_entries(&hooks, &data, old.loaded_rust_tree().as_ref());
                (Arc::new(data), entries)
            };
            let updated: Vec<(Arc<FileData>, Vec<IndexEntry>)> = match &*INDEXING_POOL {
                Some(pool) if files.len() >= MIN_PARALLEL_UPDATES => {
                    pool.install(|| files.into_par_iter().map(reindex).collect())
                }
                _ => files.into_iter().map(reindex).collect(),
            };
            self.index.clear();
            for (data, entries) in updated {
                self.index
                    .update_file_in(data.file_id(), data.source_root(), entries);
                self.files.insert(data);
            }
            self.revisions.bump_global();
            self.revisions.bump_rust_structure(false);
        });
        self.events.emit(&RustStructureChanged {
            file: None,
            in_workspace: false,
        });
    }

    // Revisions & events

    /// The equivalent of `RsPsiManager.incRustStructureModificationCount()`.
    pub fn inc_rust_structure_modification_count(&self) {
        self.apply_flags(Change::new().bump_rust_structure());
    }

    pub fn inc_cargo_modification_count(&self) {
        self.apply_flags(Change::new().bump_cargo());
    }

    /// The equivalent of `PsiManager.dropPsiCaches()`.
    pub fn drop_psi_caches(&self) {
        self.apply_flags(Change::new().drop_caches());
    }

    fn apply_flags(&self, change: &mut Change) {
        if let Err(error) = self.apply_change(std::mem::take(change)) {
            tracing::error!("{error}");
        }
    }

    /// A `CargoEventListener` keeping the database in sync with the Cargo project model, to
    /// be subscribed to the `CargoProjectsService`.
    ///
    /// Also registers the `Weak<RoverDb>` service that background tasks and event listeners
    /// use to reach the database without keeping it alive.
    pub fn cargo_event_listener(self: &Arc<RoverDb>) -> Arc<dyn CargoEventListener> {
        if self.try_service::<Weak<RoverDb>>().is_none() {
            self.register_service(Arc::new(Arc::downgrade(self)));
        }
        Arc::new(DbCargoEventListener {
            db: Arc::downgrade(self),
        })
    }

    // Dumb mode

    /// While in dumb mode, index queries fail with [`IndexNotReady`] (or return nothing).
    pub fn set_dumb_mode(&self, is_dumb: bool) {
        if self.dumb_mode.swap(is_dumb, Ordering::AcqRel) != is_dumb {
            self.events.emit(&DumbModeChanged { is_dumb });
        }
    }

    pub fn is_dumb_mode(&self) -> bool {
        self.dumb_mode.load(Ordering::Acquire)
    }

    // Services

    pub fn register_service<T>(&self, service: Arc<T>) -> Option<Arc<T>>
    where
        T: ?Sized + Send + Sync + 'static,
    {
        self.services.register(service)
    }

    /// The registered `T`. Services are registered when the database is set up, so a missing
    /// service is a wiring bug.
    pub fn service<T>(&self) -> Arc<T>
    where
        T: ?Sized + Send + Sync + 'static,
    {
        self.services
            .get::<T>()
            .unwrap_or_else(|| panic!("service {} is not registered", std::any::type_name::<T>()))
    }

    pub fn try_service<T>(&self) -> Option<Arc<T>>
    where
        T: ?Sized + Send + Sync + 'static,
    {
        self.services.get::<T>()
    }

    pub fn service_or_register<T>(&self, init: impl FnOnce() -> Arc<T>) -> Arc<T>
    where
        T: ?Sized + Send + Sync + 'static,
    {
        self.services.get_or_register(init)
    }

    pub fn cargo_projects(&self) -> Option<Arc<dyn CargoProjectsService>> {
        self.try_service::<dyn CargoProjectsService>()
    }

    // Hooks

    pub fn set_structure_change_classifier<R: Into<StructureChange>>(
        &self,
        classifier: impl Fn(FileId, Option<&SyntaxNode>, &SyntaxNode, &[TextEdit]) -> R
        + Send
        + Sync
        + 'static,
    ) {
        self.hooks.write().structure_classifier =
            Some(Arc::new(move |file_id, old_tree, new_tree, edits| {
                classifier(file_id, old_tree, new_tree, edits).into()
            }));
    }

    pub fn set_source_root_classifier(
        &self,
        classifier: impl Fn(FileId, &VfsPath) -> SourceRootKind + Send + Sync + 'static,
    ) {
        self.hooks.write().source_root_classifier = Some(Arc::new(classifier));
        self.reindex_all();
    }

    pub fn set_workspace_file_classifier(
        &self,
        classifier: impl Fn(FileId, SourceRootKind) -> bool + Send + Sync + 'static,
    ) {
        self.hooks.write().workspace_file_classifier = Some(Arc::new(classifier));
    }

    pub fn set_stub_builder(
        &self,
        builder: impl Fn(FileId, &SyntaxNode) -> Option<StubTree> + Send + Sync + 'static,
    ) {
        self.hooks.write().stub_builder = Some(Arc::new(builder));
        self.reindex_all();
    }

    /// Makes the stubs of files other than macro expansions come from `cache`, which must only
    /// hold trees built by the registered stub builder.
    pub fn set_shared_stub_cache(&self, cache: Arc<SharedStubCache>) {
        self.hooks.write().shared_stub_cache = Some(cache);
    }

    /// Makes the stubs of library files (dependencies and the standard library) come from
    /// `cache` when it has them, and stores the stubs built for them there. `None` detaches the
    /// current cache.
    pub fn set_persistent_stub_cache(&self, cache: Option<Arc<PersistentStubCache>>) {
        self.hooks.write().persistent_stubs = cache;
    }

    pub fn persistent_stub_cache(&self) -> Option<Arc<PersistentStubCache>> {
        self.hooks.read().persistent_stubs.clone()
    }

    /// Makes the syntax trees of library files come from `cache` when it has them, and stores
    /// the trees parsed for them there. `None` detaches the current cache.
    pub fn set_persistent_syntax_cache(&self, cache: Option<Arc<PersistentSyntaxCache>>) {
        self.files.set_persistent_syntax_cache(cache);
    }

    pub fn persistent_syntax_cache(&self) -> Option<Arc<PersistentSyntaxCache>> {
        self.files.persistent_syntax_cache()
    }

    /// Makes the stubs of files come from `provider` when it has them, which must be the trees
    /// the registered stub builder would build.
    pub fn set_prebuilt_stubs_provider(
        &self,
        provider: impl Fn(&VfsPath, &str) -> Option<Arc<StubTree>> + Send + Sync + 'static,
    ) {
        self.hooks.write().prebuilt_stubs = Some(Arc::new(provider));
    }

    pub fn set_stub_indexer(
        &self,
        indexer: impl Fn(FileId, &StubTree, &mut IndexSink) + Send + Sync + 'static,
    ) {
        self.hooks.write().stub_indexer = Some(Arc::new(indexer));
        self.reindex_all();
    }

    pub fn register_file_based_index<K, V>(
        &self,
        index: &FileBasedIndex<K, V>,
        indexer: impl Fn(&FileContent<'_>) -> Vec<(K, V)> + Send + Sync + 'static,
    ) where
        K: IndexKeyCodec,
        V: IndexValueCodec,
    {
        {
            let mut hooks = self.hooks.write();
            hooks.file_indexers.retain(|(id, _)| *id != index.id);
            hooks
                .file_indexers
                .push((index.id, erase_file_indexer(indexer)));
        }
        self.reindex_all();
    }

    // Files

    /// The database's view of `file_id`. Files never seen by a change are loaded from the VFS
    /// on first access; they are not indexed until a change reloads them.
    pub fn file_data(&self, file_id: FileId) -> Option<Arc<FileData>> {
        if let Some(data) = self.files.get(file_id) {
            return Some(data);
        }
        if !self.vfs.exists(file_id) || self.vfs.is_directory(file_id) {
            return None;
        }
        let path = self.vfs.path(file_id)?;
        let text = self.vfs.read_text(file_id).ok()?;
        let source_root = self.hooks.read().source_root(file_id, &path);
        Some(
            self.files
                .get_or_insert(FileData::new(file_id, path, source_root, text)),
        )
    }

    /// Registers a Rust file that exists only in the database, such as an in-memory macro
    /// expansion. Unlike other files it is not read from the VFS, and it is not indexed.
    /// `stub` is the stub tree of `text`, if it is already built.
    pub fn create_ephemeral_file(
        &self,
        path: &VfsPath,
        text: Arc<str>,
        source_root: SourceRootKind,
        stub: Option<Arc<StubTree>>,
    ) -> FileId {
        let file_id = self.vfs.intern(path);
        self.index.set_source_root(file_id, source_root);
        self.files.insert(Arc::new(FileData::new_ephemeral(
            file_id,
            path.clone(),
            source_root,
            text,
            stub,
        )));
        file_id
    }

    pub fn file_text(&self, file_id: FileId) -> Option<Arc<str>> {
        self.file_data(file_id).map(|data| data.text().clone())
    }

    pub fn file_path(&self, file_id: FileId) -> Option<VfsPath> {
        self.vfs.path(file_id)
    }

    pub fn line_index(&self, file_id: FileId) -> Option<Arc<LineIndex>> {
        self.file_data(file_id).map(|data| data.line_index())
    }

    pub fn source_root(&self, file_id: FileId) -> SourceRootKind {
        match self.files.with(file_id, FileData::source_root) {
            Some(source_root) => source_root,
            None => match self.vfs.path(file_id) {
                Some(path) => self.hooks.read().source_root(file_id, &path),
                None => SourceRootKind::Workspace,
            },
        }
    }

    /// The parsed Rust file. Panics if the [`crate::files::AstLoadGuard`] forbids it.
    pub fn parse_rust_file(&self, file_id: FileId) -> Option<Parse<RsFile>> {
        self.file_data(file_id)?;
        self.files.parse_rust(file_id)
    }

    pub fn rust_syntax(&self, file_id: FileId) -> Option<SyntaxNode> {
        self.parse_rust_file(file_id)
            .map(|parse| parse.syntax_node())
    }

    /// The parsed TOML file. Panics if the [`crate::files::AstLoadGuard`] forbids it.
    pub fn parse_toml_file(&self, file_id: FileId) -> Option<TomlFile> {
        self.file_data(file_id)?;
        self.files.parse_toml(file_id)
    }

    pub fn is_ast_loaded(&self, file_id: FileId) -> bool {
        self.files.is_ast_loaded(file_id)
    }

    /// The Rust syntax tree of `file_id` if it is already loaded. Never parses the file, so it
    /// is not subject to the [`crate::files::AstLoadGuard`].
    pub fn loaded_rust_syntax(&self, file_id: FileId) -> Option<SyntaxNode> {
        self.files.get(file_id)?.loaded_rust_tree()
    }

    pub fn unload_ast(&self, file_id: FileId) {
        self.files.unload_ast(file_id);
    }

    /// Only files accepted by `allowed` may have their syntax tree accessed from now on.
    pub fn set_ast_load_filter(&self, allowed: impl Fn(FileId) -> bool + Send + Sync + 'static) {
        self.files
            .ast_load_guard()
            .set_filter(Some(Arc::new(allowed)));
    }

    pub fn clear_ast_load_filter(&self) {
        self.files.ast_load_guard().set_filter(None);
    }

    /// Fails on any access to the syntax tree of a file accepted by `forbidden`, the
    /// equivalent of `RsTestBase.checkAstNotLoaded`.
    pub fn check_ast_not_loaded(&self, forbidden: impl Fn(FileId) -> bool + Send + Sync + 'static) {
        self.set_ast_load_filter(move |file_id| !forbidden(file_id));
    }

    /// The kind of `file_id`, `None` if it does not exist.
    pub fn file_kind(&self, file_id: FileId) -> Option<FileKind> {
        match self.files.with(file_id, FileData::kind) {
            Some(kind) => Some(kind),
            None => Some(self.file_data(file_id)?.kind()),
        }
    }

    /// The stub tree of a Rust file, built without retaining the syntax tree.
    pub fn file_stub(&self, file_id: FileId) -> Option<Arc<StubTree>> {
        if let Some(Some(stub)) = self.files.with(file_id, FileData::built_stub) {
            return stub;
        }
        let data = self.file_data(file_id)?;
        if let Some(stub) = data.built_stub() {
            return stub;
        }
        let (builder, shared, prebuilt, persistent) = {
            let hooks = self.hooks.read();
            (
                hooks.stub_builder.clone(),
                hooks.shared_stub_cache.clone(),
                hooks.prebuilt_stubs.clone(),
                hooks.persistent_stubs.clone(),
            )
        };
        data.stub(
            builder.as_deref(),
            shared.as_deref(),
            prebuilt.as_deref(),
            persistent.as_deref(),
        )
    }

    // Indices

    fn index_scope<'a>(
        &'a self,
        scope: &'a GlobalSearchScope,
    ) -> IndexScope<'a, impl Fn(FileId) -> SourceRootKind + 'a> {
        IndexScope::new(scope, |file_id| self.source_root(file_id))
    }

    fn check_index_ready(&self) -> Result<(), IndexNotReady> {
        if self.is_dumb_mode() {
            Err(IndexNotReady)
        } else {
            Ok(())
        }
    }

    /// Feeds the keys of `index` with at least one file in `scope` to `processor`, in no
    /// particular order, until it returns `false`; the equivalent of
    /// `StubIndex.processAllKeys`. Returns whether all keys were processed.
    ///
    /// `processor` must not modify the indices.
    pub fn try_stub_index_process_keys<K: IndexKeyCodec, V>(
        &self,
        index: &StubIndex<K, V>,
        scope: &GlobalSearchScope,
        mut processor: impl FnMut(K) -> bool,
    ) -> Result<bool, IndexNotReady> {
        self.check_index_ready()?;
        Ok(self
            .index
            .process_keys(index.id, &self.index_scope(scope), |key| {
                K::from_index_key(key).is_none_or(&mut processor)
            }))
    }

    /// Like [`RoverDb::try_stub_index_process_keys`], but processes no keys in dumb mode.
    pub fn stub_index_process_keys<K: IndexKeyCodec, V>(
        &self,
        index: &StubIndex<K, V>,
        scope: &GlobalSearchScope,
        processor: impl FnMut(K) -> bool,
    ) -> bool {
        self.try_stub_index_process_keys(index, scope, processor)
            .unwrap_or(true)
    }

    /// The stubs indexed under `key`, the equivalent of `StubIndex.getElements`.
    pub fn try_stub_index_get<K: IndexKeyCodec, V>(
        &self,
        index: &StubIndex<K, V>,
        key: &K,
        scope: &GlobalSearchScope,
    ) -> Result<Vec<(FileId, StubId)>, IndexNotReady> {
        self.check_index_ready()?;
        Ok(self
            .index
            .get(index.id, &key.to_index_key(), &self.index_scope(scope))
            .into_iter()
            .map(|(file_id, value)| (file_id, StubId::from_index_value(value)))
            .collect())
    }

    /// Like [`RoverDb::try_stub_index_get`], but empty in dumb mode.
    pub fn stub_index_get<K: IndexKeyCodec, V>(
        &self,
        index: &StubIndex<K, V>,
        key: &K,
        scope: &GlobalSearchScope,
    ) -> Vec<(FileId, StubId)> {
        self.try_stub_index_get(index, key, scope)
            .unwrap_or_default()
    }

    pub fn try_stub_index_all_keys<K: IndexKeyCodec, V>(
        &self,
        index: &StubIndex<K, V>,
        scope: &GlobalSearchScope,
    ) -> Result<Vec<K>, IndexNotReady> {
        self.check_index_ready()?;
        Ok(self.all_keys(index.id, scope))
    }

    pub fn stub_index_all_keys<K: IndexKeyCodec, V>(
        &self,
        index: &StubIndex<K, V>,
        scope: &GlobalSearchScope,
    ) -> Vec<K> {
        self.try_stub_index_all_keys(index, scope)
            .unwrap_or_default()
    }

    pub fn try_file_based_index_get<K: IndexKeyCodec, V: IndexValueCodec>(
        &self,
        index: &FileBasedIndex<K, V>,
        key: &K,
        scope: &GlobalSearchScope,
    ) -> Result<Vec<(FileId, V)>, IndexNotReady> {
        self.check_index_ready()?;
        Ok(self
            .index
            .get(index.id, &key.to_index_key(), &self.index_scope(scope))
            .into_iter()
            .map(|(file_id, value)| (file_id, V::from_index_value(value)))
            .collect())
    }

    pub fn file_based_index_get<K: IndexKeyCodec, V: IndexValueCodec>(
        &self,
        index: &FileBasedIndex<K, V>,
        key: &K,
        scope: &GlobalSearchScope,
    ) -> Vec<(FileId, V)> {
        self.try_file_based_index_get(index, key, scope)
            .unwrap_or_default()
    }

    pub fn try_file_based_index_all_keys<K: IndexKeyCodec, V>(
        &self,
        index: &FileBasedIndex<K, V>,
        scope: &GlobalSearchScope,
    ) -> Result<Vec<K>, IndexNotReady> {
        self.check_index_ready()?;
        Ok(self.all_keys(index.id, scope))
    }

    fn all_keys<K: IndexKeyCodec>(&self, index: IndexId, scope: &GlobalSearchScope) -> Vec<K> {
        self.index
            .all_keys(index, &self.index_scope(scope))
            .iter()
            .filter_map(K::from_index_key)
            .collect()
    }

    // Caches

    /// The cached value of `key`, recomputed with `compute` once `deps` or the tree of `key`
    /// changed. The equivalent of `CachedValuesManager.getCachedValue`.
    pub fn cached<T>(&self, key: CacheKey, deps: Deps, compute: impl FnOnce() -> T) -> T
    where
        T: Clone + Send + Sync + 'static,
    {
        self.caches
            .get_or_compute(&self.revisions, key, deps, compute)
    }

    /// Like [`RoverDb::cached`], but a cached value `is_valid` rejects is computed again, e.g.
    /// one holding the nodes of a tree that was dropped and parsed again.
    pub fn cached_validated<T>(
        &self,
        key: CacheKey,
        deps: Deps,
        is_valid: impl FnOnce(&T) -> bool,
        compute: impl FnOnce() -> T,
    ) -> T
    where
        T: Clone + Send + Sync + 'static,
    {
        self.caches
            .get_or_compute_validated(&self.revisions, key, deps, is_valid, compute)
    }

    /// Like [`RoverDb::cached`], but a value cached for a node outlives a change of its file
    /// that leaves the node untouched and is not a Rust structure modification: it is moved
    /// to the reparsed tree with [`Relocate`].
    pub fn cached_relocatable<T>(&self, key: CacheKey, deps: Deps, compute: impl FnOnce() -> T) -> T
    where
        T: Relocate + Clone + Send + Sync + 'static,
    {
        self.caches
            .get_or_compute_relocatable(&self.revisions, key, deps, compute)
    }

    /// Like [`RoverDb::cached`], but returns `None` on a recursive request of `key`.
    pub fn cached_preventing_recursion<T>(
        &self,
        key: CacheKey,
        deps: Deps,
        compute: impl FnOnce() -> T,
    ) -> Option<T>
    where
        T: Clone + Send + Sync + 'static,
    {
        self.caches
            .get_or_compute_preventing_recursion(&self.revisions, key, deps, compute)
    }

    /// The value with content hash `content` of `owner`, a node of a physical file, which
    /// outlives the changes of the file, see
    /// [`crate::preserved::PreservedCache::get_or_compute`].
    pub fn preserved<T, E>(
        &self,
        ns: CacheNs,
        owner: NodeKey,
        content: u64,
        deps: Deps,
        compute: impl FnOnce() -> Result<T, E>,
        rebind: impl FnOnce(&T, Rebind),
    ) -> Result<T, E>
    where
        T: Clone + Send + Sync + 'static,
    {
        self.caches.preserved().get_or_compute(
            &self.revisions,
            PreservedKey { ns, owner, content },
            deps,
            compute,
            rebind,
        )
    }

    /// Drops the cached values of an ephemeral tree that is no longer used.
    pub fn drop_tree_caches(&self, tree_id: TreeId) {
        self.caches.drop_tree(tree_id);
    }

    /// Ties the cached values of the ephemeral tree `derived`, made from the node `owner`, to
    /// the values of the tree of `owner`: they are dropped when that tree changes, or when
    /// another tree is made from `owner`.
    pub fn add_derived_tree(&self, owner: NodeKey, derived: TreeId) {
        self.caches.add_derived_tree(owner, derived);
    }

    pub fn set_cache_config(&self, config: CacheConfig) {
        self.caches.set_config(config);
    }
}

impl Drop for RoverDb {
    fn drop(&mut self) {
        self.vfs.unsubscribe(self.vfs_listener);
    }
}

impl fmt::Debug for RoverDb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RoverDb")
            .field("revision", &self.revisions.global_rev())
            .field("files", &self.files.len())
            .field("index", &self.index)
            .field("caches", &self.caches)
            .field("dumb_mode", &self.is_dumb_mode())
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Default)]
struct Plan {
    ops: Vec<PlannedOp>,
    /// The edits turning the VFS text of each file before the change into its text after it,
    /// for files whose changes are all known.
    edits: FxHashMap<VfsPath, Vec<TextEdit>>,
    untracked: FxHashSet<VfsPath>,
}

impl Plan {
    fn record_edit(&mut self, path: &VfsPath, edit: TextEdit) {
        if !self.untracked.contains(path) {
            self.edits.entry(path.clone()).or_default().push(edit);
        }
    }

    fn forget_edits(&mut self, path: &VfsPath) {
        self.edits.remove(path);
        self.untracked.insert(path.clone());
    }
}

#[derive(Debug)]
enum PlannedOp {
    Write { path: VfsPath, text: Arc<str> },
    CreateDirectory { path: VfsPath },
    Delete { path: VfsPath },
    RemoveOverlay { path: VfsPath },
    Reload { path: VfsPath },
}

/// `recorded` if it turns `old` into `new`, otherwise a diff of the texts.
fn consistent_edits(old: &str, new: &str, recorded: Option<Vec<TextEdit>>) -> Vec<TextEdit> {
    if let Some(recorded) = recorded {
        let mut text = old.to_owned();
        let applies = recorded.iter().all(|edit| match edit.try_apply(&text) {
            Ok(edited) => {
                text = edited;
                true
            }
            Err(_) => false,
        });
        if applies && text == new {
            return recorded;
        }
    }
    vec![text_diff(old, new)]
}

fn index_entries(hooks: &Hooks, data: &FileData, tree: Option<&SyntaxNode>) -> Vec<IndexEntry> {
    let mut entries = Vec::new();
    if data.kind() == FileKind::Rust
        && let Some(builder) = &hooks.stub_builder
    {
        let stub = match tree {
            Some(root) => {
                let stub = builder(data.file_id(), root).map(Arc::new);
                data.set_stub(stub.clone());
                stub
            }
            None => data.stub(
                Some(&**builder),
                hooks.shared_stub_cache.as_deref(),
                hooks.prebuilt_stubs.as_deref(),
                hooks.persistent_stubs.as_deref(),
            ),
        };
        if let (Some(stub), Some(indexer)) = (stub, &hooks.stub_indexer) {
            let mut sink = IndexSink::new();
            indexer(data.file_id(), &stub, &mut sink);
            entries.extend(sink.into_entries());
        }
    }
    if !hooks.file_indexers.is_empty() {
        let content = FileContent {
            file_id: data.file_id(),
            path: data.path(),
            text: data.text(),
        };
        for (index, indexer) in &hooks.file_indexers {
            entries.extend(
                indexer(&content)
                    .into_iter()
                    .map(|(key, value)| IndexEntry {
                        index: *index,
                        key,
                        value,
                    }),
            );
        }
    }
    entries
}

struct DbCargoEventListener {
    db: Weak<RoverDb>,
}

impl CargoEventListener for DbCargoEventListener {
    fn cargo_projects_updated(
        &self,
        _service: &dyn CargoProjectsService,
        projects: &[Arc<CargoProject>],
    ) {
        let Some(db) = self.db.upgrade() else {
            return;
        };
        db.apply_flags(Change::new().bump_cargo().bump_rust_structure());
        db.events.emit(&CargoProjectsChanged {
            projects: projects.to_vec(),
        });
    }

    fn drop_psi_caches(&self) {
        if let Some(db) = self.db.upgrade() {
            db.drop_psi_caches();
        }
    }

    fn inc_rust_structure_modification_count(&self) {
        if let Some(db) = self.db.upgrade() {
            db.inc_rust_structure_modification_count();
        }
    }
}

/// A read-only view of a [`RoverDb`] that blocks writers until dropped. Writers cancel the
/// snapshot's token before waiting, so long computations must check it regularly (directly or
/// through `check_canceled_current` inside [`DbSnapshot::run`]).
///
/// A snapshot stays on the thread that took it. Parallel subtasks borrow it with
/// [`DbSnapshot::spawn`] instead of taking their own.
pub struct DbSnapshot<'db> {
    db: &'db RoverDb,
    token: CancellationToken,
    _depth: SnapshotDepthGuard,
    _guard: RwLockReadGuard<'db, ()>,
}

impl<'db> DbSnapshot<'db> {
    pub fn db(&self) -> &'db RoverDb {
        self.db
    }

    pub fn token(&self) -> &CancellationToken {
        &self.token
    }

    pub fn is_cancelled(&self) -> bool {
        self.token.is_cancelled()
    }

    /// Unwinds with [`Cancelled`] if a writer is waiting.
    pub fn check_canceled(&self) {
        check_canceled(&self.token);
    }

    /// Runs `f` with the snapshot's token as the thread's active token, converting a
    /// cancellation into `Err(Cancelled)`.
    pub fn run<R>(&self, f: impl FnOnce(&DbSnapshot<'db>) -> R) -> Result<R, Cancelled> {
        Cancelled::catch(AssertUnwindSafe(|| {
            with_cancellation_token(self.token.clone(), || f(self))
        }))
    }

    /// Spawns a task borrowing this snapshot on `scope`, with the snapshot's token active.
    /// Cancellation unwinds out of the task and is re-raised by `rayon::scope`.
    pub fn spawn<'scope>(
        &'scope self,
        scope: &rayon::Scope<'scope>,
        task: impl FnOnce(&DbSnapshot<'db>) + Send + 'scope,
    ) {
        scope.spawn(move |_| {
            let _depth = SnapshotDepthGuard::enter();
            with_cancellation_token(self.token.clone(), || task(self));
        });
    }
}

impl std::ops::Deref for DbSnapshot<'_> {
    type Target = RoverDb;

    fn deref(&self) -> &RoverDb {
        self.db
    }
}

impl fmt::Debug for DbSnapshot<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DbSnapshot")
            .field("revision", &self.db.revisions.global_rev())
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{self, AssertUnwindSafe};
    use std::sync::mpsc;
    use std::thread;

    use rover_base::cancel::check_canceled_current;
    use rover_base::text::{TextRange, TextSize};
    use rover_syntax::generated::SyntaxKind;
    use rover_syntax::ptr::{NodeKey, SyntaxNodePtr};
    use rover_syntax::red::SyntaxElement;
    use smol_str::SmolStr;

    use super::*;
    use crate::cache::{CacheNs, ProjectCache};
    use crate::stubs::StubTreeBuilder;

    const NAMED: StubIndex<SmolStr, ()> = StubIndex::new(IndexId(1), "named");
    const WORDS: FileBasedIndex<SmolStr, u32> = FileBasedIndex::new(IndexId(2), "words");
    const NS: CacheNs = CacheNs::new("db-test");

    fn name_of(node: &SyntaxNode) -> Option<SmolStr> {
        node.children_with_tokens()
            .filter_map(|it| it.into_token())
            .find(|token| token.kind() == SyntaxKind::IDENTIFIER.raw())
            .map(|token| SmolStr::new(token.text()))
    }

    /// Stubs every function and struct as a child of the file stub, named by its identifier.
    fn build_stubs(_: FileId, root: &SyntaxNode) -> Option<StubTree> {
        let mut builder = StubTreeBuilder::new(SyntaxNodePtr::new(root), SmolStr::default());
        for node in root.descendants().skip(1) {
            if node.kind() == SyntaxKind::FUNCTION.raw()
                || node.kind() == SyntaxKind::STRUCT_ITEM.raw()
            {
                builder.leaf(
                    SyntaxNodePtr::new(&node),
                    name_of(&node).unwrap_or_default(),
                );
            }
        }
        Some(builder.finish())
    }

    fn index_stubs(_: FileId, stub: &StubTree, sink: &mut IndexSink) {
        for id in stub.children(stub.root()) {
            let name = stub.payload::<SmolStr>(id).unwrap();
            sink.occurrence(&NAMED, name, id);
        }
    }

    /// Edits are non-structural when they lie strictly inside the body of a function.
    fn classify(_: FileId, old: Option<&SyntaxNode>, _: &SyntaxNode, edits: &[TextEdit]) -> bool {
        let Some(old) = old else {
            return true;
        };
        let Some(edit) = edits.first() else {
            return false;
        };
        edits.len() > 1
            || edit.iter().any(|indel| {
                let range = indel.delete;
                !enclosing_nodes(old.covering_element(range))
                    .into_iter()
                    .any(|node| {
                        node.kind() == SyntaxKind::BLOCK.raw()
                            && node
                                .parent()
                                .is_some_and(|it| it.kind() == SyntaxKind::FUNCTION.raw())
                            && node.text_range().start() < range.start()
                            && range.end() < node.text_range().end()
                    })
            })
    }

    fn enclosing_nodes(element: SyntaxElement) -> Vec<SyntaxNode> {
        match element {
            SyntaxElement::Node(node) => node.ancestors().collect(),
            SyntaxElement::Token(token) => token.parent_ancestors().collect(),
        }
    }

    fn indexed_db() -> RoverDb {
        let db = RoverDb::new();
        db.set_stub_builder(build_stubs);
        db.set_stub_indexer(index_stubs);
        db.set_structure_change_classifier(classify);
        db
    }

    fn write(db: &RoverDb, path: &str, text: &str) -> FileId {
        let path = VfsPath::new_memory(path);
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        db.vfs().file_id(&path).unwrap()
    }

    fn named(db: &RoverDb, name: &str, scope: &GlobalSearchScope) -> Vec<(FileId, SmolStr)> {
        db.stub_index_get(&NAMED, &SmolStr::new(name), scope)
            .into_iter()
            .map(|(file, stub)| {
                let tree = db.file_stub(file).unwrap();
                (file, tree.payload::<SmolStr>(stub).unwrap().clone())
            })
            .collect()
    }

    fn insert_at(db: &RoverDb, file: FileId, needle: &str, text: &str) -> AppliedChange {
        let offset = db.file_text(file).unwrap().find(needle).unwrap();
        let edit = TextEdit::insert(TextSize::new(offset as u32), text);
        db.apply_change(Change::new().edit_file(file, edit).clone())
            .unwrap()
    }

    fn replace_at(db: &RoverDb, file: FileId, needle: &str, text: &str) -> AppliedChange {
        let offset = db.file_text(file).unwrap().find(needle).unwrap();
        let range = TextRange::at(TextSize::new(offset as u32), TextSize::of(needle));
        let edit = TextEdit::replace(range, text);
        db.apply_change(Change::new().edit_file(file, edit).clone())
            .unwrap()
    }

    #[test]
    fn function_body_edits_keep_the_rust_structure() {
        let db = indexed_db();
        let file = write(&db, "/main.rs", "fn main() {\n    foo();\n}\nstruct S;\n");
        let structure = db.revisions().rust_structure_rev();
        let psi = db.revisions().psi_rev();
        let file_structure = db.revisions().file_structure_rev(file);

        let applied = insert_at(&db, file, "foo", "bar();\n    ");
        assert!(!applied.rust_structure_changed);
        assert_eq!(db.revisions().rust_structure_rev(), structure);
        assert!(db.revisions().psi_rev() > psi);
        assert_eq!(db.revisions().file_content_rev(file), applied.revision);
        assert_eq!(db.revisions().file_structure_rev(file), file_structure);

        let applied = insert_at(&db, file, "struct S", "struct T;\n");
        assert!(applied.rust_structure_changed);
        assert!(db.revisions().rust_structure_rev() > structure);
        assert_eq!(db.revisions().file_structure_rev(file), applied.revision);
        assert_eq!(
            named(&db, "T", &GlobalSearchScope::All),
            [(file, SmolStr::new("T"))]
        );
    }

    #[test]
    fn structure_changes_of_libraries_bump_dependency_revisions() {
        let db = indexed_db();
        db.set_source_root_classifier(|_, path| {
            if path.as_str().starts_with("/lib/") {
                SourceRootKind::Library
            } else {
                SourceRootKind::Workspace
            }
        });
        let library = write(&db, "/lib/lib.rs", "pub fn f() {}\n");
        let workspace = write(&db, "/src/main.rs", "fn main() {}\n");
        assert_eq!(db.source_root(library), SourceRootKind::Library);
        let deps = db.revisions().deps_structure_rev();
        insert_at(&db, workspace, "fn main", "fn g() {}\n");
        assert_eq!(db.revisions().deps_structure_rev(), deps);
        insert_at(&db, library, "pub fn f", "pub fn h() {}\n");
        assert!(db.revisions().deps_structure_rev() > deps);
        assert_eq!(named(&db, "h", &GlobalSearchScope::Project), []);
        assert_eq!(named(&db, "h", &GlobalSearchScope::All).len(), 1);
        assert_eq!(named(&db, "g", &GlobalSearchScope::Project).len(), 1);
    }

    #[test]
    fn change_events_tell_workspace_changes_apart() {
        let db = indexed_db();
        db.set_source_root_classifier(|_, path| {
            if path.as_str().starts_with("/lib/") {
                SourceRootKind::Library
            } else {
                SourceRootKind::Workspace
            }
        });
        let library = write(&db, "/lib/lib.rs", "pub fn f() { 1 }\n");
        let workspace = write(&db, "/src/main.rs", "fn main() { 1 }\n");
        let log = Arc::new(Mutex::new(Vec::new()));
        db.events().subscribe::<RustPsiChanged>({
            let log = log.clone();
            move |event| {
                log.lock()
                    .push(format!("psi {:?} {}", event.file, event.in_workspace))
            }
        });
        db.events().subscribe::<RustStructureChanged>({
            let log = log.clone();
            move |event| {
                log.lock()
                    .push(format!("structure {:?} {}", event.file, event.in_workspace))
            }
        });
        insert_at(&db, workspace, "1", "22");
        insert_at(&db, library, "1", "22");
        insert_at(&db, workspace, "fn main", "fn g() {}\n");
        insert_at(&db, library, "pub fn f", "pub fn h() {}\n");
        assert_eq!(
            *log.lock(),
            [
                format!("psi {workspace:?} true"),
                format!("psi {library:?} false"),
                format!("psi {workspace:?} true"),
                format!("structure Some({workspace:?}) true"),
                format!("psi {library:?} false"),
                format!("structure Some({library:?}) false"),
            ]
        );
    }

    #[test]
    fn cached_values_follow_revisions_and_trees() {
        let db = indexed_db();
        let a = write(&db, "/a.rs", "fn a() { 1 }\n");
        let b = write(&db, "/b.rs", "fn b() { 2 }\n");
        let fn_key = |file: FileId| {
            let root = db.rust_syntax(file).unwrap();
            let function = root.first_child().unwrap();
            CacheKey::new(NS, function.node_key())
        };
        let (key_a, key_b) = (fn_key(a), fn_key(b));
        assert_ne!(key_a, key_b);
        assert_eq!(db.cached(key_a, Deps::RUST_STRUCTURE, || "a1"), "a1");
        assert_eq!(db.cached(key_b, Deps::RUST_STRUCTURE, || "b1"), "b1");
        let project = CacheKey::project(NS);
        assert_eq!(db.cached(project, Deps::RUST_STRUCTURE, || 1), 1);

        replace_at(&db, a, "1", "0");
        assert_eq!(db.caches().tree_entry_count(TreeId::from_file(a)), 0);
        assert_eq!(db.cached(key_b, Deps::RUST_STRUCTURE, || "b2"), "b1");
        assert_eq!(db.cached(project, Deps::RUST_STRUCTURE, || 2), 1);

        // The values may refer to the moved nodes of `a`.
        let applied = insert_at(&db, a, "0", "1");
        assert!(!applied.rust_structure_changed);
        assert_eq!(db.cached(key_b, Deps::RUST_STRUCTURE, || "b3"), "b3");
        assert_eq!(db.cached(project, Deps::RUST_STRUCTURE, || 3), 3);
        let deps_project = project.with_discriminator(1);
        assert_eq!(db.cached(deps_project, Deps::DEPS_STRUCTURE, || 4), 4);

        insert_at(&db, a, "fn a", "struct X;\n");
        assert_eq!(db.cached(key_b, Deps::RUST_STRUCTURE, || "b5"), "b5");
        assert_eq!(db.cached(project, Deps::RUST_STRUCTURE, || 5), 5);
        assert_eq!(db.cached(deps_project, Deps::DEPS_STRUCTURE, || 6), 4);

        let fragment = TreeId::next_ephemeral();
        db.cached(CacheKey::new(NS, fragment), Deps::NONE, || 0);
        assert_eq!(db.caches().tree_entry_count(fragment), 1);
        db.drop_tree_caches(fragment);
        assert_eq!(db.caches().tree_entry_count(fragment), 0);

        db.drop_psi_caches();
        assert_eq!(db.caches().global_entry_count(), 0);
    }

    #[test]
    fn relocatable_values_follow_nodes_untouched_by_body_edits() {
        let db = indexed_db();
        let file = write(&db, "/main.rs", "fn foo() { 1; }\nfn bar() { 2; }\n");
        let functions = || -> Vec<NodeKey> {
            let root = db.rust_syntax(file).unwrap();
            root.children().map(|it| it.node_key()).collect()
        };
        let cached = |key: NodeKey, relocatable: bool, value: &'static str| {
            let cache_key = CacheKey::new(NS, key);
            if relocatable {
                db.cached_relocatable(cache_key, Deps::RUST_STRUCTURE, || (key, value))
            } else {
                db.cached(cache_key, Deps::RUST_STRUCTURE, || (key, value))
            }
        };
        let [foo, bar] = functions()[..] else {
            panic!("expected two functions");
        };
        cached(foo, true, "foo1");
        cached(bar, true, "bar1");
        db.cached(
            CacheKey::new(NS, bar).with_discriminator(1),
            Deps::NONE,
            || 1,
        );

        insert_at(&db, file, "1", "10");
        let [new_foo, new_bar] = functions()[..] else {
            panic!("expected two functions");
        };
        assert_eq!(new_bar.ptr.range, bar.ptr.range + TextSize::new(2));
        assert_eq!(db.caches().tree_entry_count(TreeId::from_file(file)), 1);
        assert_eq!(cached(new_foo, true, "foo2"), (new_foo, "foo2"));
        assert_eq!(cached(new_bar, true, "bar2"), (new_bar, "bar1"));
        let discriminated = CacheKey::new(NS, new_bar).with_discriminator(1);
        assert_eq!(db.cached(discriminated, Deps::NONE, || 2), 2);

        insert_at(&db, file, "fn bar", "struct X;\n");
        let bar = functions()[2];
        assert_eq!(cached(bar, true, "bar3"), (bar, "bar3"));
    }

    #[test]
    fn many_relocatable_values_follow_their_nodes() {
        let db = indexed_db();
        let text: String = (0..400)
            .map(|index| format!("fn f{index}() {{ 1; }}\n"))
            .collect();
        let file = write(&db, "/main.rs", &text);
        let functions = || -> Vec<NodeKey> {
            let root = db.rust_syntax(file).unwrap();
            root.children().map(|it| it.node_key()).collect()
        };
        let cached = |key: NodeKey, value: usize| {
            db.cached_relocatable(CacheKey::new(NS, key), Deps::RUST_STRUCTURE, || {
                (key, value)
            })
        };
        for (index, key) in functions().into_iter().enumerate() {
            cached(key, index);
        }

        insert_at(&db, file, "1", "10");
        let moved = functions();
        assert_eq!(
            db.caches().tree_entry_count(TreeId::from_file(file)),
            moved.len() - 1
        );
        assert_eq!(cached(moved[0], 1000), (moved[0], 1000));
        for (index, key) in moved.into_iter().enumerate().skip(1) {
            assert_eq!(cached(key, 1000), (key, index));
        }
    }

    /// Like [`classify`], but an edit inside a body containing `struct` invalidates the body.
    fn classify_with_local_items(
        file_id: FileId,
        old: Option<&SyntaxNode>,
        new: &SyntaxNode,
        edits: &[TextEdit],
    ) -> StructureChange {
        if classify(file_id, old, new, edits) {
            return StructureChange::Structural;
        }
        let (Some(old), Some(edit)) = (old, edits.first()) else {
            return StructureChange::LOCAL;
        };
        let scopes = edit
            .iter()
            .filter_map(|indel| {
                enclosing_nodes(old.covering_element(indel.delete))
                    .into_iter()
                    .find(|node| node.kind() == SyntaxKind::BLOCK.raw())
            })
            .filter(|block| block.text().to_string().contains("struct"))
            .map(|block| block.text_range())
            .collect();
        StructureChange::Local { scopes }
    }

    #[test]
    fn changes_of_local_items_invalidate_their_scope_only() {
        let db = indexed_db();
        db.set_structure_change_classifier(classify_with_local_items);
        let file = write(
            &db,
            "/main.rs",
            "fn foo() { struct S; 1; }\nfn bar() { 2; }\nfn baz() { 3; }\n",
        );
        let nodes = |kind: SyntaxKind| -> Vec<NodeKey> {
            let root = db.rust_syntax(file).unwrap();
            root.descendants()
                .filter(|it| it.kind() == kind.raw())
                .map(|it| it.node_key())
                .collect()
        };
        let cached = |key: NodeKey, value: u32| {
            db.cached_relocatable(CacheKey::new(NS, key), Deps::RUST_STRUCTURE, || value)
        };
        let structure = db.revisions().rust_structure_rev();
        let local_struct = nodes(SyntaxKind::STRUCT_ITEM)[0];
        let bar = nodes(SyntaxKind::FUNCTION)[1];
        cached(local_struct, 1);
        cached(bar, 1);

        let applied = insert_at(&db, file, "1;", "10");
        assert!(!applied.rust_structure_changed);
        assert_eq!(db.revisions().rust_structure_rev(), structure);
        assert_eq!(cached(nodes(SyntaxKind::STRUCT_ITEM)[0], 2), 2);
        assert_eq!(cached(nodes(SyntaxKind::FUNCTION)[1], 2), 1);

        let baz = nodes(SyntaxKind::FUNCTION)[2];
        cached(baz, 3);
        insert_at(&db, file, "2;", "20");
        assert_eq!(cached(nodes(SyntaxKind::FUNCTION)[2], 4), 3);
    }

    #[test]
    fn preserved_values_are_found_by_their_content() {
        use crate::preserved::Rebind;

        let db = indexed_db();
        let file = write(
            &db,
            "/main.rs",
            "fn foo() { 1; }\nfn bar() { 1; }\nfn baz() { 2; }\n",
        );
        let blocks = || -> Vec<(NodeKey, u64)> {
            let root = db.rust_syntax(file).unwrap();
            root.descendants()
                .filter(|it| it.kind() == SyntaxKind::BLOCK.raw())
                .map(|it| {
                    let text = it.text().to_string();
                    (it.node_key(), u64::from(text.contains('2')))
                })
                .collect()
        };
        let rebinds = Mutex::new(Vec::new());
        let next = std::sync::atomic::AtomicU32::new(0);
        let get = |(key, content): (NodeKey, u64)| -> u32 {
            let result: Result<u32, ()> = db.caches().preserved().get_or_compute(
                db.revisions(),
                PreservedKey {
                    ns: NS,
                    owner: key,
                    content,
                },
                Deps::CARGO,
                || Ok(next.fetch_add(1, Ordering::Relaxed)),
                |value, how| rebinds.lock().push((*value, how)),
            );
            result.unwrap()
        };
        let stats = || db.caches().preserved().stats(NS);

        let [foo, bar, baz] = blocks()[..] else {
            panic!("expected three blocks");
        };
        assert_eq!([get(foo), get(bar), get(baz)], [0, 1, 2]);
        assert_eq!([get(foo), get(bar)], [0, 1]);
        assert_eq!(stats().misses, 3);
        assert_eq!(stats().hits, 2);

        // A structure modification: the values are taken over by content
        insert_at(&db, file, "fn foo", "struct X;\n");
        let [foo, bar, baz] = blocks()[..] else {
            panic!("expected three blocks");
        };
        let mut taken = [get(bar), get(foo)];
        taken.sort();
        assert_eq!(taken, [0, 1]);
        assert_eq!(get(baz), 2);
        assert_eq!(stats().misses, 3);
        assert!(
            rebinds
                .lock()
                .iter()
                .all(|(_, how)| *how == Rebind::Reclaimed)
        );
        let bar_value = get(bar);

        // A body edit: the claims of untouched nodes follow them
        rebinds.lock().clear();
        insert_at(&db, file, "1; }\nfn bar", "0");
        let [foo, bar, _] = blocks()[..] else {
            panic!("expected three blocks");
        };
        assert_eq!(get(bar), bar_value);
        assert_eq!(get(foo), 1 - bar_value);
        assert_eq!(
            *rebinds.lock(),
            [
                (bar_value, Rebind::Moved),
                (1 - bar_value, Rebind::Reclaimed)
            ]
        );
        assert_eq!(stats().misses, 3);

        db.caches().preserved().set_max_entries_per_tree(1);
        db.apply_change(Change::new().bump_cargo().clone()).unwrap();
        let [_, _, baz] = blocks()[..] else {
            panic!("expected three blocks");
        };
        assert_eq!(get(baz), 3);
        assert_eq!(
            db.caches()
                .preserved()
                .tree_entry_count(TreeId::from_file(file)),
            1
        );

        db.apply_change(
            Change::new()
                .delete_file(VfsPath::new_memory("/main.rs"))
                .clone(),
        )
        .unwrap();
        assert_eq!(
            db.caches()
                .preserved()
                .tree_entry_count(TreeId::from_file(file)),
            0
        );
    }

    #[test]
    fn relocated_values_are_dropped_when_nodes_of_other_files_move() {
        let db = indexed_db();
        let a = write(&db, "/a.rs", "fn foo() { 1; }\nfn bar() { 2; }\n");
        let b = write(&db, "/b.rs", "fn baz() { 3; }\n");
        let bar = || {
            let root = db.rust_syntax(a).unwrap();
            CacheKey::new(NS, root.children().nth(1).unwrap().node_key())
        };
        let edit = || TextEdit::insert(TextSize::new(11), "0");
        db.cached_relocatable(bar(), Deps::RUST_STRUCTURE, || 1);

        db.apply_change(Change::new().edit_file(a, edit()).clone())
            .unwrap();
        assert_eq!(db.cached_relocatable(bar(), Deps::RUST_STRUCTURE, || 2), 1);

        db.rust_syntax(b).unwrap();
        db.apply_change(
            Change::new()
                .edit_file(a, edit())
                .edit_file(b, edit())
                .clone(),
        )
        .unwrap();
        assert_eq!(db.cached_relocatable(bar(), Deps::RUST_STRUCTURE, || 3), 3);
    }

    #[test]
    fn project_cache() {
        static CACHE: LazyLock<ProjectCache<u32, String>> =
            LazyLock::new(|| ProjectCache::new("db-test-project-cache"));
        let db = indexed_db();
        let file = write(&db, "/main.rs", "fn main() { 1; }\n");
        assert_eq!(CACHE.get_or_put(&db, 1, || "one".into()), "one");
        assert_eq!(CACHE.get_or_put(&db, 1, || "uno".into()), "one");
        replace_at(&db, file, "1", "2");
        assert_eq!(CACHE.get_or_put(&db, 1, || "uno".into()), "one");
        insert_at(&db, file, "2", "3");
        assert_eq!(CACHE.get_or_put(&db, 1, || "uno".into()), "uno");
        db.inc_rust_structure_modification_count();
        assert_eq!(CACHE.get_or_put(&db, 1, || "eins".into()), "eins");
        let other = indexed_db();
        assert_eq!(CACHE.get_or_put(&other, 1, || "other".into()), "other");
    }

    #[test]
    fn incremental_stub_index() {
        let db = indexed_db();
        let a = write(&db, "/a.rs", "fn foo() {}\nstruct Bar;\n");
        let b = write(&db, "/b.rs", "fn foo() {}\n");
        let all = GlobalSearchScope::All;
        assert_eq!(
            named(&db, "foo", &all),
            [(a, "foo".into()), (b, "foo".into())]
        );
        assert_eq!(named(&db, "Bar", &all), [(a, "Bar".into())]);
        assert_eq!(
            db.stub_index_all_keys(&NAMED, &all),
            [SmolStr::new("Bar"), SmolStr::new("foo")]
        );

        write(&db, "/a.rs", "fn baz() {}\n");
        assert_eq!(named(&db, "foo", &all), [(b, "foo".into())]);
        assert!(named(&db, "Bar", &all).is_empty());
        assert_eq!(named(&db, "baz", &all), [(a, "baz".into())]);
        assert_eq!(named(&db, "foo", &GlobalSearchScope::files([a])), []);

        let applied = db
            .apply_change(
                Change::new()
                    .delete_file(VfsPath::new_memory("/b.rs"))
                    .clone(),
            )
            .unwrap();
        assert_eq!(applied.deleted_files, [b]);
        assert!(applied.rust_structure_changed);
        assert!(named(&db, "foo", &all).is_empty());
        assert!(db.file_text(b).is_none());
        assert_eq!(db.index().indexed_files(), [a]);
    }

    #[test]
    fn indexing_hooks_reindex_existing_files() {
        let db = RoverDb::new();
        let file = write(&db, "/a.rs", "struct Late;\n");
        assert!(named(&db, "Late", &GlobalSearchScope::All).is_empty());
        db.set_stub_builder(build_stubs);
        db.set_stub_indexer(index_stubs);
        assert_eq!(
            named(&db, "Late", &GlobalSearchScope::All),
            [(file, "Late".into())]
        );

        db.register_file_based_index(&WORDS, |content| {
            content
                .text
                .split_whitespace()
                .map(|word| (SmolStr::new(word), content.text.len() as u32))
                .collect()
        });
        assert_eq!(
            db.file_based_index_get(&WORDS, &SmolStr::new("struct"), &GlobalSearchScope::All),
            [(file, 13)]
        );
    }

    #[test]
    fn many_files_are_indexed_in_parallel() {
        let db = indexed_db();
        let mut change = Change::new();
        for index in 0..32 {
            change.set_file_text(
                VfsPath::new_memory(&format!("/f{index}.rs")),
                format!("fn common() {{}}\nfn f{index}() {{}}\n"),
            );
        }
        let applied = db.apply_change(change).unwrap();
        assert_eq!(applied.changed_files.len(), 32);
        assert_eq!(named(&db, "common", &GlobalSearchScope::All).len(), 32);
        assert_eq!(named(&db, "f17", &GlobalSearchScope::All).len(), 1);
    }

    #[test]
    fn reloading_local_directories() {
        let dir = tempfile::tempdir().unwrap();
        let root = camino::Utf8Path::from_path(dir.path()).unwrap();
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "pub struct OnDisk;\n").unwrap();
        std::fs::write(root.join("src/other.rs"), "pub struct Other;\n").unwrap();
        let db = indexed_db();
        let lib = db
            .vfs()
            .intern(&VfsPath::new_local(root.join("src/lib.rs")));
        assert_eq!(&*db.file_text(lib).unwrap(), "pub struct OnDisk;\n");
        assert!(!db.file_data(lib).unwrap().is_indexed());
        assert!(named(&db, "OnDisk", &GlobalSearchScope::All).is_empty());

        let revision = db.revisions().psi_rev();
        db.apply_change(Change::new().reload_file(VfsPath::new_local(root)).clone())
            .unwrap();
        assert_eq!(db.revisions().psi_rev(), revision.next());
        assert_eq!(
            named(&db, "OnDisk", &GlobalSearchScope::All),
            [(lib, "OnDisk".into())]
        );
        assert_eq!(named(&db, "Other", &GlobalSearchScope::All).len(), 1);

        let path = VfsPath::new_local(root.join("src/lib.rs"));
        db.apply_change(
            Change::new()
                .set_file_text(path.clone(), "pub struct Unsaved;\n")
                .clone(),
        )
        .unwrap();
        assert_eq!(named(&db, "Unsaved", &GlobalSearchScope::All).len(), 1);
        assert_eq!(
            std::fs::read_to_string(root.join("src/lib.rs")).unwrap(),
            "pub struct OnDisk;\n"
        );
        db.apply_change(Change::new().remove_overlay(path).clone())
            .unwrap();
        assert_eq!(named(&db, "OnDisk", &GlobalSearchScope::All).len(), 1);
    }

    #[test]
    fn reloading_many_local_files_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = camino::Utf8Path::from_path(dir.path()).unwrap();
        std::fs::create_dir(root.join("src")).unwrap();
        for index in 0..20 {
            std::fs::write(
                root.join(format!("src/f{index}.rs")),
                format!("pub struct S{index};\n"),
            )
            .unwrap();
        }
        let db = indexed_db();
        let reload_all = || {
            let mut change = Change::new();
            for index in 0..20 {
                change.reload_file(VfsPath::new_local(root.join(format!("src/f{index}.rs"))));
            }
            db.apply_change(change).unwrap();
        };
        reload_all();
        for index in 0..20 {
            let name = format!("S{index}");
            assert_eq!(named(&db, &name, &GlobalSearchScope::All).len(), 1);
        }

        std::fs::remove_file(root.join("src/f3.rs")).unwrap();
        std::fs::write(root.join("src/f4.rs"), "pub struct Changed;\n").unwrap();
        reload_all();
        assert!(named(&db, "S3", &GlobalSearchScope::All).is_empty());
        assert!(named(&db, "S4", &GlobalSearchScope::All).is_empty());
        assert_eq!(named(&db, "Changed", &GlobalSearchScope::All).len(), 1);
        assert_eq!(named(&db, "S5", &GlobalSearchScope::All).len(), 1);

        std::fs::remove_file(root.join("src/f5.rs")).unwrap();
        db.apply_change(Change::new().reload_file(VfsPath::new_local(root)).clone())
            .unwrap();
        assert!(named(&db, "S5", &GlobalSearchScope::All).is_empty());
        assert_eq!(named(&db, "S6", &GlobalSearchScope::All).len(), 1);
    }

    #[test]
    fn dumb_mode() {
        let db = indexed_db();
        write(&db, "/a.rs", "fn foo() {}\n");
        let key = SmolStr::new("foo");
        let seen = Arc::new(Mutex::new(Vec::new()));
        db.events().subscribe::<DumbModeChanged>({
            let seen = seen.clone();
            move |event| seen.lock().push(event.is_dumb)
        });
        db.set_dumb_mode(true);
        assert!(db.is_dumb_mode());
        assert_eq!(
            db.try_stub_index_get(&NAMED, &key, &GlobalSearchScope::All),
            Err(IndexNotReady)
        );
        assert!(
            db.stub_index_get(&NAMED, &key, &GlobalSearchScope::All)
                .is_empty()
        );
        assert!(
            db.stub_index_all_keys(&NAMED, &GlobalSearchScope::All)
                .is_empty()
        );
        db.set_dumb_mode(true);
        db.set_dumb_mode(false);
        assert_eq!(
            db.stub_index_get(&NAMED, &key, &GlobalSearchScope::All)
                .len(),
            1
        );
        assert_eq!(*seen.lock(), [true, false]);
    }

    #[test]
    fn check_ast_not_loaded() {
        let db = indexed_db();
        let main = write(&db, "/main.rs", "fn main() {}\n");
        let other = write(&db, "/other.rs", "fn other() {}\n");
        db.unload_ast(other);
        db.check_ast_not_loaded(move |file| file != main);
        assert!(db.rust_syntax(main).is_some());
        let found = db.stub_index_get(&NAMED, &SmolStr::new("other"), &GlobalSearchScope::All);
        assert_eq!(found.len(), 1);
        let stub = db.file_stub(other).unwrap();
        assert_eq!(stub.children(stub.root()).len(), 1);
        assert!(!db.is_ast_loaded(other));
        let result = panic::catch_unwind(AssertUnwindSafe(|| db.rust_syntax(other)));
        assert!(result.is_err());
        db.clear_ast_load_filter();
        assert!(db.rust_syntax(other).is_some());
    }

    #[test]
    fn invalid_changes_are_not_applied() {
        let db = indexed_db();
        let file = write(&db, "/a.rs", "fn a() {}\n");
        let revision = db.revisions().global_rev();
        let mut change = Change::new();
        change.set_file_text(VfsPath::new_memory("/b.rs"), "fn b() {}\n");
        change.edit_file(
            file,
            TextEdit::delete(TextRange::new(TextSize::new(0), TextSize::new(100))),
        );
        assert!(matches!(
            db.apply_change(change),
            Err(ChangeError::InvalidEdit { .. })
        ));
        assert_eq!(db.revisions().global_rev(), revision);
        assert!(
            db.vfs()
                .file_id(&VfsPath::new_memory("/b.rs"))
                .is_none_or(|it| !db.vfs().exists(it))
        );

        let unknown = db.apply_change(
            Change::new()
                .edit_file(FileId(999), TextEdit::default())
                .clone(),
        );
        assert!(matches!(unknown, Err(ChangeError::UnknownFile(_))));
    }

    #[test]
    fn chained_edits_of_one_file() {
        let db = indexed_db();
        let file = write(&db, "/a.rs", "fn a() {}\n");
        let mut change = Change::new();
        change.edit_file(file, TextEdit::insert(TextSize::new(0), "struct S;\n"));
        change.edit_file(file, TextEdit::insert(TextSize::new(0), "// head\n"));
        db.apply_change(change).unwrap();
        assert_eq!(
            &*db.file_text(file).unwrap(),
            "// head\nstruct S;\nfn a() {}\n"
        );
        assert_eq!(named(&db, "S", &GlobalSearchScope::All).len(), 1);
    }

    #[test]
    fn events_after_changes() {
        let db = indexed_db();
        let log = Arc::new(Mutex::new(Vec::new()));
        db.events().subscribe::<FilesChanged>({
            let log = log.clone();
            move |event| {
                log.lock()
                    .push(format!("files {:?} {:?}", event.changed, event.deleted))
            }
        });
        db.events().subscribe::<RustPsiChanged>({
            let log = log.clone();
            move |event| {
                log.lock().push(format!(
                    "psi {:?} {}",
                    event.file, event.is_structure_modification
                ))
            }
        });
        db.events().subscribe::<RustStructureChanged>({
            let log = log.clone();
            move |event| log.lock().push(format!("structure {:?}", event.file))
        });
        let file = write(&db, "/a.rs", "fn a() { 1 }\n");
        insert_at(&db, file, "1", "2");
        let toml = write(&db, "/Cargo.toml", "[package]\n");
        assert_eq!(
            *log.lock(),
            [
                format!("files [{file:?}] []"),
                format!("psi {file:?} true"),
                format!("structure Some({file:?})"),
                format!("files [{file:?}] []"),
                format!("psi {file:?} false"),
                format!("files [{toml:?}] []"),
            ]
        );
        assert!(db.parse_toml_file(toml).is_some());
    }

    #[test]
    fn macro_expansions_are_indexed() {
        let db = indexed_db();
        let mut change = Change::new();
        change.write_macro_expansion("/a/b/expansion.rs", "struct Expanded;\n");
        db.apply_change(change).unwrap();
        let overlay = db.macro_overlay();
        let file = overlay.file_id(db.vfs(), "/a/b/expansion.rs").unwrap();
        assert!(overlay.contains(file));
        assert_eq!(db.source_root(file), SourceRootKind::MacroExpansion);
        assert!(named(&db, "Expanded", &GlobalSearchScope::All).is_empty());
        assert_eq!(
            named(&db, "Expanded", &GlobalSearchScope::WithMacros),
            [(file, "Expanded".into())]
        );

        db.apply_change(Change::new().delete_macro_expansion("/a").clone())
            .unwrap();
        assert!(overlay.is_empty());
        assert!(named(&db, "Expanded", &GlobalSearchScope::WithMacros).is_empty());
    }

    #[test]
    fn writes_cancel_snapshots() {
        let db = Arc::new(indexed_db());
        let file = write(&db, "/a.rs", "fn a() {}\n");
        let (started, wait_started) = mpsc::channel();
        let reader = thread::spawn({
            let db = db.clone();
            move || {
                let snapshot = db.snapshot();
                started.send(()).unwrap();
                snapshot.run(|snapshot| -> () {
                    loop {
                        assert!(snapshot.file_text(file).is_some());
                        check_canceled_current();
                        thread::yield_now();
                    }
                })
            }
        });
        wait_started.recv().unwrap();
        let token = db.cancellation_token();
        insert_at(&db, file, "fn a", "struct S;\n");
        assert!(token.is_cancelled());
        assert_eq!(reader.join().unwrap(), Err(Cancelled));
        let snapshot = db.snapshot();
        assert!(!snapshot.is_cancelled());
        assert_eq!(
            &*snapshot.file_text(file).unwrap(),
            "struct S;\nfn a() {}\n"
        );
    }

    #[test]
    fn subtasks_borrow_the_snapshot() {
        let db = indexed_db();
        let file = write(&db, "/a.rs", "fn a() {}\n");
        let snapshot = db.snapshot();
        let lens = Mutex::new(Vec::new());
        rayon::scope(|scope| {
            for _ in 0..4 {
                let lens = &lens;
                snapshot.spawn(scope, move |snapshot| {
                    snapshot.check_canceled();
                    lens.lock().push(snapshot.file_text(file).unwrap().len());
                });
            }
        });
        assert_eq!(*lens.lock(), [10; 4]);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn nested_snapshots_are_rejected() {
        let db = RoverDb::new();
        let snapshot = db.snapshot();
        let nested = panic::catch_unwind(AssertUnwindSafe(|| {
            rayon::scope(|scope| snapshot.spawn(scope, |snapshot| drop(snapshot.db().snapshot())));
        }));
        assert!(nested.is_err());
        drop(snapshot);
        drop(db.snapshot());
    }

    #[test]
    fn services() {
        let db = RoverDb::new();
        assert!(db.try_service::<String>().is_none());
        db.register_service(Arc::new(String::from("service")));
        assert_eq!(*db.service::<String>(), "service");
        assert!(db.cargo_projects().is_none());
    }

    #[test]
    fn cargo_listener_bumps_revisions() {
        let db = Arc::new(RoverDb::new());
        let listener = db.cargo_event_listener();
        let cargo = db.revisions().cargo_rev();
        let structure = db.revisions().rust_structure_rev();
        listener.inc_rust_structure_modification_count();
        assert!(db.revisions().rust_structure_rev() > structure);
        db.inc_cargo_modification_count();
        assert!(db.revisions().cargo_rev() > cargo);
    }
}
