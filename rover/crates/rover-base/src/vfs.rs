//! The virtual file system, Rover's replacement for IntelliJ's `VirtualFile`,
//! `LocalFileSystem` and `LightVirtualFile`.
//!
//! Every path ever looked up gets a stable [`FileId`]. Content comes from three layers: unsaved
//! buffer overlays shadow everything, then the in-memory and macro expansion file systems, then
//! the local disk.

mod vfs_path;

pub use self::vfs_path::VfsPath;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, SystemTime};

use camino::Utf8Path;
use parking_lot::RwLock;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::ids::FileId;
use crate::stdext::HashCode;

#[derive(Debug, thiserror::Error)]
pub enum VfsError {
    #[error("file not found: {0}")]
    NotFound(VfsPath),
    #[error("not a directory: {0}")]
    NotADirectory(VfsPath),
    #[error("is a directory: {0}")]
    IsADirectory(VfsPath),
    #[error("unknown file id: {0:?}")]
    UnknownFileId(FileId),
    #[error("{path}: {source}")]
    Io {
        path: VfsPath,
        #[source]
        source: io::Error,
    },
}

impl VfsError {
    fn from_io(path: &VfsPath, error: io::Error) -> VfsError {
        match error.kind() {
            io::ErrorKind::NotFound => VfsError::NotFound(path.clone()),
            io::ErrorKind::IsADirectory => VfsError::IsADirectory(path.clone()),
            io::ErrorKind::NotADirectory => VfsError::NotADirectory(path.clone()),
            _ => VfsError::Io {
                path: path.clone(),
                source: error,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VfsEventKind {
    Created,
    Changed,
    Deleted,
}

/// A change of the visible state of a file, reported to [`Vfs::subscribe`] listeners.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VfsEvent {
    pub file_id: FileId,
    pub path: VfsPath,
    pub kind: VfsEventKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VfsListenerId(u64);

type Listener = Arc<dyn Fn(&[VfsEvent]) + Send + Sync>;

struct ListenerEntry {
    id: VfsListenerId,
    listener: Listener,
    /// Whether [`Vfs::with_deferred_notifications`] holds back the notifications of the listener.
    deferrable: bool,
}

/// The notification batches held back by [`Vfs::with_deferred_notifications`], to be delivered
/// with [`Vfs::notify`].
#[must_use = "deferred notifications are lost unless passed to `Vfs::notify`"]
#[derive(Debug, Default)]
pub struct DeferredNotifications {
    batches: Vec<Vec<VfsEvent>>,
}

struct DeferScope {
    vfs: u64,
    batches: Vec<Vec<VfsEvent>>,
}

thread_local! {
    static DEFER_SCOPES: RefCell<Vec<DeferScope>> = const { RefCell::new(Vec::new()) };
}

struct DeferGuard;

impl Drop for DeferGuard {
    fn drop(&mut self) {
        DEFER_SCOPES.with_borrow_mut(|scopes| scopes.pop());
    }
}

static NEXT_VFS_ID: AtomicU64 = AtomicU64::new(0);

/// The texts of files on disk that were not modified recently, shared by all [`Vfs`]es of the
/// process, so that databases opening the same library sources read them only once and see the
/// same text allocations.
///
/// An entry is valid as long as the length and the modification time of the file are the same.
/// A file modified within [`DiskTextCache::QUIET_PERIOD`] before it was read is not cached, as
/// a later write in the same timestamp tick would go unnoticed.
struct DiskTextCache {
    entries: RwLock<FxHashMap<camino::Utf8PathBuf, DiskText>>,
    bytes: AtomicUsize,
}

struct DiskText {
    len: u64,
    modified: SystemTime,
    text: Arc<str>,
}

impl DiskTextCache {
    const QUIET_PERIOD: Duration = Duration::from_secs(5);
    const CAPACITY_BYTES: usize = 256 << 20;

    fn get(&self, path: &Utf8Path, metadata: &fs::Metadata) -> Option<Arc<str>> {
        let modified = metadata.modified().ok()?;
        let entries = self.entries.read();
        let cached = entries.get(path)?;
        (cached.len == metadata.len() && cached.modified == modified).then(|| cached.text.clone())
    }

    fn insert(&self, path: &Utf8Path, metadata: &fs::Metadata, text: &Arc<str>) {
        let Ok(modified) = metadata.modified() else {
            return;
        };
        let is_quiet = SystemTime::now()
            .duration_since(modified)
            .is_ok_and(|age| age >= DiskTextCache::QUIET_PERIOD);
        if !is_quiet
            || metadata.len() != text.len() as u64
            || self.bytes.load(Ordering::Relaxed) + text.len() > DiskTextCache::CAPACITY_BYTES
        {
            return;
        }
        let replaced = self.entries.write().insert(
            path.to_owned(),
            DiskText {
                len: metadata.len(),
                modified,
                text: text.clone(),
            },
        );
        self.bytes.fetch_add(text.len(), Ordering::Relaxed);
        if let Some(replaced) = replaced {
            self.bytes.fetch_sub(replaced.text.len(), Ordering::Relaxed);
        }
    }
}

static DISK_TEXTS: LazyLock<DiskTextCache> = LazyLock::new(|| DiskTextCache {
    entries: RwLock::default(),
    bytes: AtomicUsize::new(0),
});

#[derive(Clone)]
struct Content {
    text: Arc<str>,
}

impl Content {
    fn new(text: Arc<str>) -> Content {
        Content { text }
    }
}

enum Node {
    File(Content),
    Directory,
}

struct Entry {
    /// The file in the in-memory or macro expansion file system; always `None` for local paths,
    /// whose state lives on disk.
    node: Option<Node>,
    overlay: Option<Content>,
    /// Children that exist in memory: the whole tree of in-memory file systems, and the
    /// ancestors of overlays for local paths (so unsaved new files show up in listings).
    virtual_children: BTreeMap<SmolStr, FileId>,
    stamp: u64,
    /// Whether the local file existed when the disk was last observed.
    disk_exists: Option<bool>,
}

/// The number of paths of a chunk of [`InternedPaths`].
const PATH_CHUNK: usize = 1024;

/// A snapshot of the interned paths of a [`Vfs`], indexed by their ids. Snapshots share the
/// storage of all but the most recently interned paths.
#[derive(Debug, Clone)]
pub struct InternedPaths {
    chunks: Vec<Arc<[VfsPath]>>,
    len: usize,
}

impl InternedPaths {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = &VfsPath> {
        self.chunks.iter().flat_map(|chunk| chunk.iter())
    }

    /// Whether the first `len` paths of both snapshots are the same.
    pub fn has_same_prefix(&self, other: &InternedPaths, len: usize) -> bool {
        if len > self.len || len > other.len {
            return false;
        }
        self.chunks
            .iter()
            .zip(&other.chunks)
            .enumerate()
            .take_while(|(index, _)| index * PATH_CHUNK < len)
            .all(|(index, (a, b))| {
                let end = (len - index * PATH_CHUNK).min(PATH_CHUNK);
                Arc::ptr_eq(a, b) || a[..end] == b[..end]
            })
    }
}

#[derive(Default)]
struct VfsState {
    paths: Vec<VfsPath>,
    /// The full chunks of `paths`, shared by the snapshots [`Vfs::interned_paths`] takes.
    path_chunks: Vec<Arc<[VfsPath]>>,
    ids: FxHashMap<VfsPath, FileId>,
    /// The interned local paths and the directories leading to them, by parent directory. Lets
    /// [`Vfs::refresh`] find the interned paths below a directory without visiting all paths.
    local_children: FxHashMap<VfsPath, Vec<VfsPath>>,
    entries: Vec<Entry>,
    last_stamp: u64,
}

impl VfsState {
    fn intern(&mut self, path: &VfsPath) -> FileId {
        if let Some(&file_id) = self.ids.get(path) {
            return file_id;
        }
        let Ok(raw) = u32::try_from(self.paths.len()) else {
            panic!("the VFS ran out of file ids");
        };
        let file_id = FileId(raw);
        self.last_stamp += 1;
        self.paths.push(path.clone());
        if self.paths.len().is_multiple_of(PATH_CHUNK) {
            let chunk = &self.paths[self.paths.len() - PATH_CHUNK..];
            self.path_chunks.push(Arc::from(chunk));
        }
        if path.is_local() {
            self.link_local(path);
        }
        self.ids.insert(path.clone(), file_id);
        self.entries.push(Entry {
            node: None,
            overlay: None,
            virtual_children: BTreeMap::new(),
            stamp: self.last_stamp,
            disk_exists: None,
        });
        file_id
    }

    /// Adds a newly interned local `path` to [`VfsState::local_children`], together with the
    /// ancestors that are neither interned nor have interned descendants yet.
    fn link_local(&mut self, path: &VfsPath) {
        if self.local_children.contains_key(path) {
            return;
        }
        let mut child = path.clone();
        while let Some(parent) = child.parent() {
            let linked =
                self.local_children.contains_key(&parent) || self.ids.contains_key(&parent);
            self.local_children
                .entry(parent.clone())
                .or_default()
                .push(child);
            if linked {
                break;
            }
            child = parent;
        }
    }

    /// The interned local paths equal to or below `root`.
    fn local_subtree(&self, root: &VfsPath, result: &mut Vec<FileId>) {
        let mut stack = vec![root];
        while let Some(path) = stack.pop() {
            if let Some(&file_id) = self.ids.get(path) {
                result.push(file_id);
            }
            if let Some(children) = self.local_children.get(path) {
                stack.extend(children);
            }
        }
    }

    fn entry(&self, file_id: FileId) -> Option<&Entry> {
        self.entries.get(file_id.0 as usize)
    }

    fn entry_mut(&mut self, file_id: FileId) -> &mut Entry {
        &mut self.entries[file_id.0 as usize]
    }

    fn path(&self, file_id: FileId) -> &VfsPath {
        &self.paths[file_id.0 as usize]
    }

    fn event(&mut self, file_id: FileId, kind: VfsEventKind, events: &mut Vec<VfsEvent>) {
        self.last_stamp += 1;
        let stamp = self.last_stamp;
        self.entry_mut(file_id).stamp = stamp;
        events.push(VfsEvent {
            file_id,
            path: self.path(file_id).clone(),
            kind,
        });
    }

    fn has_memory_presence(&self, file_id: FileId) -> bool {
        self.entry(file_id).is_some_and(|entry| {
            entry.node.is_some() || entry.overlay.is_some() || !entry.virtual_children.is_empty()
        })
    }

    /// Links `file_id` into the virtual children of its ancestors.
    fn link(&mut self, file_id: FileId) {
        let mut child = file_id;
        while let Some(parent_path) = self.path(child).parent() {
            let name = SmolStr::new(self.path(child).name());
            let parent = self.intern(&parent_path);
            let already_linked = self
                .entry(parent)
                .is_some_and(|it| !it.virtual_children.is_empty());
            self.entry_mut(parent).virtual_children.insert(name, child);
            if already_linked {
                break;
            }
            child = parent;
        }
    }

    /// Unlinks `file_id` and its ancestors from their parents once they no longer exist in
    /// memory.
    fn unlink_unused(&mut self, file_id: FileId) {
        let mut child = file_id;
        while !self.has_memory_presence(child) {
            let Some(parent_path) = self.path(child).parent() else {
                break;
            };
            let Some(&parent) = self.ids.get(&parent_path) else {
                break;
            };
            let child_path = &self.paths[child.0 as usize];
            let parent_entry = &mut self.entries[parent.0 as usize];
            if parent_entry.virtual_children.get(child_path.name()) == Some(&child) {
                parent_entry.virtual_children.remove(child_path.name());
            }
            child = parent;
        }
    }

    /// Creates the missing ancestor directories of an in-memory `path`.
    fn ensure_virtual_parents(
        &mut self,
        path: &VfsPath,
        events: &mut Vec<VfsEvent>,
    ) -> Result<(), VfsError> {
        let mut ancestors = Vec::new();
        let mut current = path.parent();
        while let Some(ancestor) = current {
            current = ancestor.parent();
            ancestors.push(ancestor);
        }
        for ancestor in ancestors.into_iter().rev() {
            let file_id = self.intern(&ancestor);
            match &self.entry_mut(file_id).node {
                Some(Node::Directory) => {}
                Some(Node::File(_)) => return Err(VfsError::NotADirectory(ancestor)),
                None => {
                    let visible = self.has_memory_presence(file_id);
                    self.entry_mut(file_id).node = Some(Node::Directory);
                    self.link(file_id);
                    if !visible {
                        self.event(file_id, VfsEventKind::Created, events);
                    }
                }
            }
        }
        Ok(())
    }

    fn descendants_post_order(&self, file_id: FileId, result: &mut Vec<FileId>) {
        if let Some(entry) = self.entry(file_id) {
            for &child in entry.virtual_children.values() {
                self.descendants_post_order(child, result);
            }
        }
        result.push(file_id);
    }
}

/// A thread-safe virtual file system assigning stable [`FileId`]s to normalized [`VfsPath`]s.
pub struct Vfs {
    state: RwLock<VfsState>,
    listeners: RwLock<Vec<ListenerEntry>>,
    next_listener_id: AtomicU64,
    id: u64,
}

impl Default for Vfs {
    fn default() -> Vfs {
        Vfs::new()
    }
}

impl fmt::Debug for Vfs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Vfs")
            .field("files", &self.state.read().paths.len())
            .finish()
    }
}

impl Vfs {
    pub fn new() -> Vfs {
        Vfs {
            state: RwLock::new(VfsState::default()),
            listeners: RwLock::new(Vec::new()),
            next_listener_id: AtomicU64::new(0),
            id: NEXT_VFS_ID.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// Returns the id of `path`, assigning a new one if the path was never seen before. The
    /// file does not need to exist.
    pub fn intern(&self, path: &VfsPath) -> FileId {
        if let Some(&file_id) = self.state.read().ids.get(path) {
            return file_id;
        }
        self.state.write().intern(path)
    }

    /// The id of `path` if it was ever interned.
    pub fn file_id(&self, path: &VfsPath) -> Option<FileId> {
        self.state.read().ids.get(path).copied()
    }

    pub fn path(&self, file_id: FileId) -> Option<VfsPath> {
        self.state.read().paths.get(file_id.0 as usize).cloned()
    }

    /// The paths of all interned files, indexed by their ids.
    pub fn interned_paths(&self) -> InternedPaths {
        let state = self.state.read();
        let mut chunks = state.path_chunks.clone();
        let tail = &state.paths[chunks.len() * PATH_CHUNK..];
        if !tail.is_empty() {
            chunks.push(Arc::from(tail));
        }
        InternedPaths {
            chunks,
            len: state.paths.len(),
        }
    }

    /// A handle to an interned file, whether or not it currently exists.
    pub fn file(&self, file_id: FileId) -> Option<VirtualFile<'_>> {
        let known = (file_id.0 as usize) < self.state.read().paths.len();
        known.then_some(VirtualFile { vfs: self, file_id })
    }

    /// A handle to the file at `path` if it exists.
    pub fn find_file(&self, path: &VfsPath) -> Option<VirtualFile<'_>> {
        let file_id = match self.file_id(path) {
            Some(file_id) => file_id,
            None => {
                let on_disk = path.as_local().is_some_and(|local| local.exists());
                if !on_disk {
                    return None;
                }
                self.intern(path)
            }
        };
        self.exists(file_id)
            .then_some(VirtualFile { vfs: self, file_id })
    }

    pub fn exists(&self, file_id: FileId) -> bool {
        let local_path = {
            let state = self.state.read();
            if state.has_memory_presence(file_id) {
                return true;
            }
            match state.paths.get(file_id.0 as usize) {
                Some(VfsPath::Local(path)) => path.clone(),
                _ => return false,
            }
        };
        local_path.exists()
    }

    pub fn is_directory(&self, file_id: FileId) -> bool {
        let local_path = {
            let state = self.state.read();
            let Some(entry) = state.entry(file_id) else {
                return false;
            };
            if entry.overlay.is_some() {
                return false;
            }
            match entry.node {
                Some(Node::Directory) => return true,
                Some(Node::File(_)) => return false,
                None if !entry.virtual_children.is_empty() => return true,
                None => {}
            }
            match state.path(file_id) {
                VfsPath::Local(path) => path.clone(),
                VfsPath::Memory(_) | VfsPath::Macro(_) => return false,
            }
        };
        local_path.is_dir()
    }

    pub fn read_text(&self, file_id: FileId) -> Result<Arc<str>, VfsError> {
        Ok(self.read_content(file_id)?.text)
    }

    pub fn content_hash(&self, file_id: FileId) -> Result<HashCode, VfsError> {
        Ok(HashCode::compute(&self.read_content(file_id)?.text))
    }

    fn read_content(&self, file_id: FileId) -> Result<Content, VfsError> {
        let path = {
            let state = self.state.read();
            let entry = state
                .entry(file_id)
                .ok_or(VfsError::UnknownFileId(file_id))?;
            let path = state.path(file_id);
            if let Some(overlay) = &entry.overlay {
                return Ok(overlay.clone());
            }
            match &entry.node {
                Some(Node::File(content)) => return Ok(content.clone()),
                Some(Node::Directory) => return Err(VfsError::IsADirectory(path.clone())),
                None if !entry.virtual_children.is_empty() => {
                    return Err(VfsError::IsADirectory(path.clone()));
                }
                None => {}
            }
            path.clone()
        };
        let VfsPath::Local(local) = &path else {
            return Err(VfsError::NotFound(path));
        };
        let metadata = fs::metadata(local).map_err(|error| VfsError::from_io(&path, error))?;
        if metadata.is_dir() {
            return Err(VfsError::IsADirectory(path));
        }
        if let Some(text) = DISK_TEXTS.get(local, &metadata) {
            return Ok(Content::new(text));
        }
        let bytes = fs::read(local).map_err(|error| VfsError::from_io(&path, error))?;
        let text: Arc<str> = match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(error) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
        }
        .into();
        DISK_TEXTS.insert(local, &metadata, &text);
        Ok(Content::new(text))
    }

    /// The length of the file content in bytes, or `0` for directories and missing files.
    pub fn length(&self, file_id: FileId) -> u64 {
        let local_path = {
            let state = self.state.read();
            let Some(entry) = state.entry(file_id) else {
                return 0;
            };
            if let Some(overlay) = &entry.overlay {
                return overlay.text.len() as u64;
            }
            match &entry.node {
                Some(Node::File(content)) => return content.text.len() as u64,
                Some(Node::Directory) => return 0,
                None => {}
            }
            match state.path(file_id) {
                VfsPath::Local(path) => path.clone(),
                VfsPath::Memory(_) | VfsPath::Macro(_) => return 0,
            }
        };
        fs::metadata(&local_path)
            .ok()
            .filter(|metadata| metadata.is_file())
            .map_or(0, |metadata| metadata.len())
    }

    /// A counter that changes every time the file is created, changed or deleted through the
    /// VFS (or such a change is observed by [`Vfs::refresh`]).
    pub fn modification_stamp(&self, file_id: FileId) -> u64 {
        self.state
            .read()
            .entry(file_id)
            .map_or(0, |entry| entry.stamp)
    }

    /// The children of a directory sorted by name; empty for files and missing directories.
    pub fn children(&self, file_id: FileId) -> Vec<FileId> {
        let (path, mut children) = {
            let state = self.state.read();
            let Some(entry) = state.entry(file_id) else {
                return Vec::new();
            };
            if entry.overlay.is_some() || matches!(entry.node, Some(Node::File(_))) {
                return Vec::new();
            }
            let children: BTreeMap<SmolStr, Option<FileId>> = entry
                .virtual_children
                .iter()
                .map(|(name, &child)| (name.clone(), Some(child)))
                .collect();
            (state.path(file_id).clone(), children)
        };
        let mut on_disk = Vec::new();
        if let VfsPath::Local(directory) = &path {
            on_disk = list_directory(directory);
            for name in &on_disk {
                children.entry(name.clone()).or_insert(None);
            }
        }
        if children.values().all(Option::is_some) && on_disk.is_empty() {
            return children.into_values().flatten().collect();
        }
        let mut state = self.state.write();
        for name in on_disk {
            let child = state.intern(&path.join(&name));
            state.entry_mut(child).disk_exists = Some(true);
            children.insert(name, Some(child));
        }
        children.into_values().flatten().collect()
    }

    /// Creates or updates a file. In-memory parent directories are created implicitly; local
    /// files are written to disk.
    pub fn write_file(
        &self,
        path: &VfsPath,
        text: impl Into<Arc<str>>,
    ) -> Result<FileId, VfsError> {
        let text = text.into();
        match path {
            VfsPath::Local(local) => {
                let created = self.write_local(path, local, |local| fs::write(local, &*text))?;
                Ok(self.record_local_creation(path, created, true))
            }
            VfsPath::Memory(_) | VfsPath::Macro(_) => self.mutate(|state, events| {
                state.ensure_virtual_parents(path, events)?;
                let file_id = state.intern(path);
                let visible = state.has_memory_presence(file_id);
                let entry = state.entry_mut(file_id);
                let kind = match &entry.node {
                    Some(Node::Directory) => return Err(VfsError::IsADirectory(path.clone())),
                    Some(Node::File(content)) if content.text == text => return Ok(file_id),
                    Some(Node::File(_)) => VfsEventKind::Changed,
                    None if visible => VfsEventKind::Changed,
                    None => VfsEventKind::Created,
                };
                entry.node = Some(Node::File(Content::new(text)));
                state.link(file_id);
                if state.entry_mut(file_id).overlay.is_none() {
                    state.event(file_id, kind, events);
                }
                Ok(file_id)
            }),
        }
    }

    /// Creates a directory together with its missing ancestors.
    pub fn create_directory(&self, path: &VfsPath) -> Result<FileId, VfsError> {
        match path {
            VfsPath::Local(local) => {
                let created =
                    self.write_local(path, local, |local| match fs::create_dir(local) {
                        Err(error)
                            if error.kind() == io::ErrorKind::AlreadyExists && local.is_dir() =>
                        {
                            Ok(())
                        }
                        result => result,
                    })?;
                Ok(self.record_local_creation(path, created, false))
            }
            VfsPath::Memory(_) | VfsPath::Macro(_) => self.mutate(|state, events| {
                state.ensure_virtual_parents(path, events)?;
                let file_id = state.intern(path);
                let visible = state.has_memory_presence(file_id);
                match state.entry_mut(file_id).node {
                    Some(Node::Directory) => return Ok(file_id),
                    Some(Node::File(_)) => return Err(VfsError::NotADirectory(path.clone())),
                    None => {}
                }
                state.entry_mut(file_id).node = Some(Node::Directory);
                state.link(file_id);
                if !visible {
                    state.event(file_id, VfsEventKind::Created, events);
                }
                Ok(file_id)
            }),
        }
    }

    /// Creates the missing parents of a local path, then runs `write`. Returns the paths that
    /// did not exist before, outermost first.
    fn write_local(
        &self,
        path: &VfsPath,
        local: &Utf8Path,
        write: impl FnOnce(&Utf8Path) -> io::Result<()>,
    ) -> Result<Vec<VfsPath>, VfsError> {
        let mut created = Vec::new();
        let mut current = Some(local);
        while let Some(ancestor) = current.filter(|it| !it.as_str().is_empty() && !it.exists()) {
            created.push(VfsPath::Local(ancestor.to_owned()));
            current = ancestor.parent();
        }
        created.reverse();
        if let Some(parent) = local.parent().filter(|it| !it.as_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|error| VfsError::from_io(path, error))?;
        }
        write(local).map_err(|error| VfsError::from_io(path, error))?;
        Ok(created)
    }

    /// Records the local paths created by [`Vfs::write_local`]; `path` itself is reported as
    /// changed if it existed before and `report_change` is set.
    fn record_local_creation(
        &self,
        path: &VfsPath,
        created: Vec<VfsPath>,
        report_change: bool,
    ) -> FileId {
        self.mutate(|state, events| {
            for created_path in &created {
                let file_id = state.intern(created_path);
                state.entry_mut(file_id).disk_exists = Some(true);
                if state.entry_mut(file_id).overlay.is_none() {
                    state.event(file_id, VfsEventKind::Created, events);
                }
            }
            let file_id = state.intern(path);
            let entry = state.entry_mut(file_id);
            entry.disk_exists = Some(true);
            if report_change && created.last() != Some(path) && entry.overlay.is_none() {
                state.event(file_id, VfsEventKind::Changed, events);
            }
            file_id
        })
    }

    /// Deletes a file or a directory with all its contents.
    pub fn delete(&self, path: &VfsPath) -> Result<(), VfsError> {
        if let VfsPath::Local(local) = path {
            let metadata =
                fs::symlink_metadata(local).map_err(|error| VfsError::from_io(path, error))?;
            let removed = if metadata.is_dir() {
                fs::remove_dir_all(local)
            } else {
                fs::remove_file(local)
            };
            removed.map_err(|error| VfsError::from_io(path, error))?;
        }
        self.mutate(|state, events| {
            let Some(&root) = state.ids.get(path) else {
                return if path.is_local() {
                    Ok(())
                } else {
                    Err(VfsError::NotFound(path.clone()))
                };
            };
            let removed: Vec<FileId> = if path.is_local() {
                let mut removed: Vec<FileId> = state
                    .ids
                    .iter()
                    .filter(|(it, _)| it.starts_with(path))
                    .map(|(_, &file_id)| file_id)
                    .collect();
                removed.sort_by(|a, b| state.path(*b).cmp(state.path(*a)));
                removed
            } else {
                if state.entry_mut(root).node.is_none() {
                    return Err(VfsError::NotFound(path.clone()));
                }
                let mut removed = Vec::new();
                state.descendants_post_order(root, &mut removed);
                removed
            };
            for file_id in removed {
                let entry = state.entry_mut(file_id);
                let existed = if path.is_local() {
                    entry.disk_exists.replace(false) != Some(false)
                } else {
                    entry.node.take().is_some()
                };
                if existed && entry.overlay.is_none() {
                    state.event(file_id, VfsEventKind::Deleted, events);
                }
                state.unlink_unused(file_id);
            }
            Ok(())
        })
    }

    /// Shadows the content of `path` with an unsaved buffer.
    pub fn set_overlay(&self, path: &VfsPath, text: impl Into<Arc<str>>) -> FileId {
        let content = Content::new(text.into());
        let on_disk = path.as_local().is_some_and(|local| local.is_file());
        self.mutate(|state, events| {
            let file_id = state.intern(path);
            let entry = state.entry_mut(file_id);
            let kind = match &entry.overlay {
                Some(overlay) if overlay.text == content.text => None,
                Some(_) => Some(VfsEventKind::Changed),
                None => match &entry.node {
                    Some(Node::File(file)) if file.text == content.text => None,
                    Some(_) => Some(VfsEventKind::Changed),
                    None if on_disk => Some(VfsEventKind::Changed),
                    None => Some(VfsEventKind::Created),
                },
            };
            entry.overlay = Some(content);
            state.link(file_id);
            if let Some(kind) = kind {
                state.event(file_id, kind, events);
            }
            file_id
        })
    }

    /// Drops the unsaved buffer of `path`, revealing the underlying file again.
    pub fn remove_overlay(&self, path: &VfsPath) {
        let on_disk = path.as_local().is_some_and(|local| local.exists());
        self.mutate(|state, events| {
            let Some(&file_id) = state.ids.get(path) else {
                return;
            };
            if state.entry_mut(file_id).overlay.take().is_none() {
                return;
            }
            let visible = on_disk || state.has_memory_presence(file_id);
            let kind = if visible {
                VfsEventKind::Changed
            } else {
                VfsEventKind::Deleted
            };
            state.event(file_id, kind, events);
            state.unlink_unused(file_id);
        });
    }

    /// The files shadowed by unsaved buffers, sorted.
    pub fn overlays(&self) -> Vec<FileId> {
        self.state
            .read()
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.overlay.is_some())
            .map(|(index, _)| FileId(index as u32))
            .collect()
    }

    pub fn has_overlay(&self, file_id: FileId) -> bool {
        self.state
            .read()
            .entry(file_id)
            .is_some_and(|entry| entry.overlay.is_some())
    }

    /// Re-examines a local path and everything below it on disk, reporting the changes made
    /// outside of the VFS. Changes hidden by overlays are recorded but not reported.
    pub fn refresh(&self, path: &VfsPath) {
        self.refresh_many(std::slice::from_ref(path));
    }

    /// [`Vfs::refresh`] for several paths at once, reporting all changes as one batch. Returns
    /// the ids of the interned paths that were re-examined, sorted.
    pub fn refresh_many(&self, paths: &[VfsPath]) -> Vec<FileId> {
        let paths: Vec<&VfsPath> = paths.iter().filter(|it| it.is_local()).collect();
        if paths.is_empty() {
            return Vec::new();
        }
        let targets: Vec<(FileId, VfsPath)> = {
            let mut state = self.state.write();
            for path in &paths {
                state.intern(path);
            }
            let mut file_ids = Vec::new();
            for path in &paths {
                state.local_subtree(path, &mut file_ids);
            }
            file_ids.sort_unstable();
            file_ids.dedup();
            file_ids
                .into_iter()
                .map(|file_id| (file_id, state.path(file_id).clone()))
                .collect()
        };
        let file_ids = targets.iter().map(|(file_id, _)| *file_id).collect();
        let observed: Vec<(FileId, bool)> = targets
            .into_iter()
            .map(|(file_id, path)| {
                let exists = path.as_local().is_some_and(|local| local.exists());
                (file_id, exists)
            })
            .collect();
        self.mutate(|state, events| {
            for (file_id, exists) in observed {
                let entry = state.entry_mut(file_id);
                let previous = entry.disk_exists.replace(exists);
                let kind = match (previous, exists) {
                    (Some(false), true) => VfsEventKind::Created,
                    (Some(true) | None, true) => VfsEventKind::Changed,
                    (Some(true), false) => VfsEventKind::Deleted,
                    (Some(false) | None, false) => continue,
                };
                if entry.overlay.is_none() {
                    state.event(file_id, kind, events);
                }
            }
        });
        file_ids
    }

    /// Registers a listener notified after every batch of changes. Listeners run on the thread
    /// making the change, after the VFS lock was released, unless the change is made inside
    /// [`Vfs::with_deferred_notifications`].
    pub fn subscribe(
        &self,
        listener: impl Fn(&[VfsEvent]) + Send + Sync + 'static,
    ) -> VfsListenerId {
        self.add_listener(listener, true)
    }

    /// Like [`Vfs::subscribe`], but the listener is always notified right away, also inside
    /// [`Vfs::with_deferred_notifications`]. Such a listener must not call back into code that
    /// the deferral protects.
    pub fn subscribe_immediate(
        &self,
        listener: impl Fn(&[VfsEvent]) + Send + Sync + 'static,
    ) -> VfsListenerId {
        self.add_listener(listener, false)
    }

    fn add_listener(
        &self,
        listener: impl Fn(&[VfsEvent]) + Send + Sync + 'static,
        deferrable: bool,
    ) -> VfsListenerId {
        let id = VfsListenerId(self.next_listener_id.fetch_add(1, Ordering::Relaxed));
        self.listeners.write().push(ListenerEntry {
            id,
            listener: Arc::new(listener),
            deferrable,
        });
        id
    }

    pub fn unsubscribe(&self, id: VfsListenerId) {
        self.listeners.write().retain(|it| it.id != id);
    }

    /// Runs `f`, holding back the notifications of the listeners registered with
    /// [`Vfs::subscribe`] about the changes `f` makes on this thread. This lets `f` run under a
    /// lock that the listeners need. The caller delivers them with [`Vfs::notify`] once it
    /// released the lock. Nested calls leave the delivery to the outermost one.
    pub fn with_deferred_notifications<R>(
        &self,
        f: impl FnOnce() -> R,
    ) -> (R, DeferredNotifications) {
        let nested = DEFER_SCOPES.with_borrow(|scopes| scopes.iter().any(|it| it.vfs == self.id));
        if nested {
            return (f(), DeferredNotifications::default());
        }
        DEFER_SCOPES.with_borrow_mut(|scopes| {
            scopes.push(DeferScope {
                vfs: self.id,
                batches: Vec::new(),
            })
        });
        let _guard = DeferGuard;
        let result = f();
        let batches = DEFER_SCOPES.with_borrow_mut(|scopes| {
            let scope = scopes
                .last_mut()
                .expect("invariant: the scope was pushed above");
            std::mem::take(&mut scope.batches)
        });
        (result, DeferredNotifications { batches })
    }

    /// Delivers the notifications held back by [`Vfs::with_deferred_notifications`].
    pub fn notify(&self, notifications: DeferredNotifications) {
        for events in notifications.batches {
            let listeners: Vec<Listener> = self
                .listeners
                .read()
                .iter()
                .filter(|it| it.deferrable)
                .map(|it| it.listener.clone())
                .collect();
            for listener in listeners {
                listener(&events);
            }
        }
    }

    fn mutate<R>(&self, f: impl FnOnce(&mut VfsState, &mut Vec<VfsEvent>) -> R) -> R {
        let mut events = Vec::new();
        let result = f(&mut self.state.write(), &mut events);
        if !events.is_empty() {
            let listeners: Vec<(bool, Listener)> = self
                .listeners
                .read()
                .iter()
                .map(|it| (it.deferrable, it.listener.clone()))
                .collect();
            let deferred = DEFER_SCOPES.with_borrow_mut(|scopes| {
                let scope = scopes.iter_mut().find(|it| it.vfs == self.id)?;
                scope.batches.push(events.clone());
                Some(())
            });
            for (deferrable, listener) in listeners {
                if !(deferrable && deferred.is_some()) {
                    listener(&events);
                }
            }
        }
        result
    }
}

fn list_directory(directory: &Utf8Path) -> Vec<SmolStr> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) => {
            if !matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) {
                tracing::warn!("failed to list {directory}: {error}");
            }
            return Vec::new();
        }
    };
    entries
        .filter_map(|entry| match entry {
            Ok(entry) => entry.file_name().into_string().ok().map(SmolStr::from),
            Err(error) => {
                tracing::warn!("failed to list {directory}: {error}");
                None
            }
        })
        .collect()
}

/// A handle to a file of a [`Vfs`], the equivalent of IntelliJ's `VirtualFile`.
#[derive(Clone, Copy)]
pub struct VirtualFile<'a> {
    vfs: &'a Vfs,
    file_id: FileId,
}

impl<'a> VirtualFile<'a> {
    pub fn vfs(&self) -> &'a Vfs {
        self.vfs
    }

    pub fn file_id(&self) -> FileId {
        self.file_id
    }

    pub fn path(&self) -> VfsPath {
        self.vfs.state.read().path(self.file_id).clone()
    }

    pub fn url(&self) -> String {
        self.vfs.state.read().path(self.file_id).url()
    }

    pub fn name(&self) -> SmolStr {
        SmolStr::new(self.vfs.state.read().path(self.file_id).name())
    }

    pub fn extension(&self) -> Option<SmolStr> {
        self.vfs
            .state
            .read()
            .path(self.file_id)
            .extension()
            .map(SmolStr::new)
    }

    pub fn name_without_extension(&self) -> SmolStr {
        SmolStr::new(
            self.vfs
                .state
                .read()
                .path(self.file_id)
                .name_without_extension(),
        )
    }

    pub fn parent(&self) -> Option<VirtualFile<'a>> {
        let parent = self.path().parent()?;
        let file_id = self.vfs.intern(&parent);
        Some(VirtualFile {
            vfs: self.vfs,
            file_id,
        })
    }

    pub fn children(&self) -> Vec<VirtualFile<'a>> {
        self.vfs
            .children(self.file_id)
            .into_iter()
            .map(|file_id| VirtualFile {
                vfs: self.vfs,
                file_id,
            })
            .collect()
    }

    pub fn find_child(&self, name: &str) -> Option<VirtualFile<'a>> {
        if matches!(name, "" | "." | "..") || name.contains('/') || !self.is_directory() {
            return None;
        }
        self.vfs.find_file(&self.path().join(name))
    }

    /// Resolves a `/`-separated path (which may contain `.` and `..`) relative to this file.
    pub fn find_file_by_relative_path(&self, relative_path: &str) -> Option<VirtualFile<'a>> {
        self.vfs
            .find_file(&self.path().join(relative_path.trim_start_matches('/')))
    }

    pub fn is_directory(&self) -> bool {
        self.vfs.is_directory(self.file_id)
    }

    pub fn is_valid(&self) -> bool {
        self.vfs.exists(self.file_id)
    }

    pub fn read_text(&self) -> Result<Arc<str>, VfsError> {
        self.vfs.read_text(self.file_id)
    }

    pub fn content_hash(&self) -> Result<HashCode, VfsError> {
        self.vfs.content_hash(self.file_id)
    }

    pub fn length(&self) -> u64 {
        self.vfs.length(self.file_id)
    }

    pub fn modification_stamp(&self) -> u64 {
        self.vfs.modification_stamp(self.file_id)
    }
}

impl PartialEq for VirtualFile<'_> {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.vfs, other.vfs) && self.file_id == other.file_id
    }
}

impl Eq for VirtualFile<'_> {}

impl std::hash::Hash for VirtualFile<'_> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.file_id.hash(state);
    }
}

impl fmt::Debug for VirtualFile<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "VirtualFile({})", self.path())
    }
}

impl fmt::Display for VirtualFile<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.path(), f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;

    fn memory(path: &str) -> VfsPath {
        VfsPath::new_memory(path)
    }

    #[test]
    fn interned_paths_share_full_chunks() {
        let vfs = Vfs::new();
        for index in 0..PATH_CHUNK + 10 {
            vfs.intern(&memory(&format!("/f{index}.rs")));
        }
        let before = vfs.interned_paths();
        vfs.intern(&memory("/last.rs"));
        let after = vfs.interned_paths();
        assert_eq!(before.len(), PATH_CHUNK + 10);
        assert_eq!(after.len(), PATH_CHUNK + 11);
        assert!(Arc::ptr_eq(&before.chunks[0], &after.chunks[0]));
        assert!(after.has_same_prefix(&before, before.len()));
        assert!(!after.has_same_prefix(&before, after.len()));
        assert_eq!(after.iter().last(), Some(&memory("/last.rs")));
        assert_eq!(
            after.iter().nth(PATH_CHUNK + 3),
            vfs.path(FileId((PATH_CHUNK + 3) as u32)).as_ref()
        );

        let other = Vfs::new();
        other.intern(&memory("/other.rs"));
        assert!(!other.interned_paths().has_same_prefix(&before, 1));
        assert!(other.interned_paths().has_same_prefix(&before, 0));
    }

    fn names(files: &[VirtualFile<'_>]) -> Vec<String> {
        files.iter().map(|file| file.name().to_string()).collect()
    }

    fn record_events(vfs: &Vfs) -> Arc<Mutex<Vec<(String, VfsEventKind)>>> {
        let events = Arc::new(Mutex::new(Vec::new()));
        vfs.subscribe({
            let events = events.clone();
            move |batch| {
                let mut events = events.lock();
                events.extend(batch.iter().map(|it| (it.path.to_string(), it.kind)));
            }
        });
        events
    }

    #[test]
    fn memory_files_and_directories() {
        let vfs = Vfs::new();
        let main = vfs
            .write_file(&memory("/src/main.rs"), "fn main() {}")
            .unwrap();
        vfs.write_file(&memory("/src/foo/mod.rs"), "").unwrap();
        vfs.write_file(&memory("/Cargo.toml"), "[package]").unwrap();

        assert_eq!(vfs.intern(&memory("src/./main.rs")), main);
        let file = vfs.file(main).unwrap();
        assert_eq!(file.name(), "main.rs");
        assert_eq!(file.extension().as_deref(), Some("rs"));
        assert_eq!(file.name_without_extension(), "main");
        assert_eq!(&*file.read_text().unwrap(), "fn main() {}");
        assert_eq!(file.length(), 12);
        assert_eq!(
            file.content_hash().unwrap(),
            HashCode::compute("fn main() {}")
        );
        assert!(file.is_valid());
        assert!(!file.is_directory());

        let src = file.parent().unwrap();
        assert!(src.is_directory());
        assert_eq!(names(&src.children()), ["foo", "main.rs"]);
        let root = src.parent().unwrap();
        assert_eq!(root.path(), memory("/"));
        assert_eq!(names(&root.children()), ["Cargo.toml", "src"]);
        assert!(root.parent().is_none());

        assert_eq!(
            root.find_file_by_relative_path("src/foo/../main.rs"),
            Some(file)
        );
        assert_eq!(src.find_child("main.rs"), Some(file));
        assert!(src.find_child("missing.rs").is_none());
        assert!(file.find_child("x").is_none());
        assert!(matches!(src.read_text(), Err(VfsError::IsADirectory(_))));

        assert!(matches!(
            vfs.write_file(&memory("/src/main.rs/x.rs"), ""),
            Err(VfsError::NotADirectory(_))
        ));
        assert!(matches!(
            vfs.write_file(&memory("/src"), ""),
            Err(VfsError::IsADirectory(_))
        ));
        assert!(matches!(
            vfs.create_directory(&memory("/Cargo.toml")),
            Err(VfsError::NotADirectory(_))
        ));
    }

    #[test]
    fn memory_and_macro_file_systems_are_distinct() {
        let vfs = Vfs::new();
        let in_memory = vfs.write_file(&memory("/a.rs"), "memory").unwrap();
        let expansion = vfs
            .write_file(&VfsPath::parse("macro:///a.rs"), "macro")
            .unwrap();
        assert_ne!(in_memory, expansion);
        assert_eq!(&*vfs.read_text(expansion).unwrap(), "macro");
        assert!(vfs.find_file(&VfsPath::new_macro("/b.rs")).is_none());
    }

    #[test]
    fn delete_removes_subtrees() {
        let vfs = Vfs::new();
        let lib = vfs.write_file(&memory("/src/lib.rs"), "").unwrap();
        let nested = vfs.write_file(&memory("/src/a/b.rs"), "").unwrap();
        let events = record_events(&vfs);

        vfs.delete(&memory("/src")).unwrap();
        assert!(!vfs.exists(lib));
        assert!(!vfs.exists(nested));
        assert!(vfs.children(vfs.intern(&memory("/"))).is_empty());
        assert_eq!(
            *events.lock(),
            [
                ("memory:///src/a/b.rs".to_owned(), VfsEventKind::Deleted),
                ("memory:///src/a".to_owned(), VfsEventKind::Deleted),
                ("memory:///src/lib.rs".to_owned(), VfsEventKind::Deleted),
                ("memory:///src".to_owned(), VfsEventKind::Deleted),
            ]
        );
        assert!(matches!(
            vfs.delete(&memory("/src")),
            Err(VfsError::NotFound(_))
        ));

        let recreated = vfs.write_file(&memory("/src/lib.rs"), "").unwrap();
        assert_eq!(recreated, lib);
    }

    #[test]
    fn overlays_shadow_files() {
        let vfs = Vfs::new();
        let path = memory("/src/lib.rs");
        let file_id = vfs.write_file(&path, "saved").unwrap();
        let stamp = vfs.modification_stamp(file_id);
        let events = record_events(&vfs);

        vfs.set_overlay(&path, "unsaved");
        assert_eq!(&*vfs.read_text(file_id).unwrap(), "unsaved");
        assert!(vfs.has_overlay(file_id));
        assert!(vfs.modification_stamp(file_id) > stamp);
        vfs.set_overlay(&path, "unsaved");
        vfs.remove_overlay(&path);
        assert_eq!(&*vfs.read_text(file_id).unwrap(), "saved");

        let scratch = memory("/scratch/new.rs");
        let scratch_id = vfs.set_overlay(&scratch, "new");
        let scratch_dir = vfs.file(scratch_id).unwrap().parent().unwrap();
        assert!(scratch_dir.is_directory());
        assert_eq!(names(&scratch_dir.children()), ["new.rs"]);
        vfs.remove_overlay(&scratch);
        assert!(!vfs.exists(scratch_id));
        assert!(!scratch_dir.is_valid());
        assert_eq!(
            names(&vfs.file(vfs.intern(&memory("/"))).unwrap().children()),
            ["src"]
        );

        assert_eq!(
            *events.lock(),
            [
                ("memory:///src/lib.rs".to_owned(), VfsEventKind::Changed),
                ("memory:///src/lib.rs".to_owned(), VfsEventKind::Changed),
                ("memory:///scratch/new.rs".to_owned(), VfsEventKind::Created),
                ("memory:///scratch/new.rs".to_owned(), VfsEventKind::Deleted),
            ]
        );
    }

    #[test]
    fn write_events() {
        let vfs = Vfs::new();
        let events = record_events(&vfs);
        vfs.write_file(&memory("/a/b.rs"), "1").unwrap();
        vfs.write_file(&memory("/a/b.rs"), "1").unwrap();
        vfs.write_file(&memory("/a/b.rs"), "2").unwrap();
        vfs.create_directory(&memory("/a/c")).unwrap();
        assert_eq!(
            *events.lock(),
            [
                ("memory:///".to_owned(), VfsEventKind::Created),
                ("memory:///a".to_owned(), VfsEventKind::Created),
                ("memory:///a/b.rs".to_owned(), VfsEventKind::Created),
                ("memory:///a/b.rs".to_owned(), VfsEventKind::Changed),
                ("memory:///a/c".to_owned(), VfsEventKind::Created),
            ]
        );
    }

    #[test]
    fn disk_texts_of_old_files_are_shared() {
        let dir = tempfile::tempdir().unwrap();
        let root = Utf8Path::from_path(dir.path()).unwrap().to_owned();
        let old = root.join("old.rs");
        let recent = root.join("recent.rs");
        fs::write(&old, "fn old() {}").unwrap();
        fs::write(&recent, "fn recent() {}").unwrap();
        let long_ago = SystemTime::now() - 2 * DiskTextCache::QUIET_PERIOD;
        fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(long_ago)
            .unwrap();

        let read = |path: &Utf8Path| {
            let vfs = Vfs::new();
            let file = vfs.find_file(&VfsPath::new_local(path)).unwrap();
            file.read_text().unwrap()
        };
        assert!(Arc::ptr_eq(&read(&old), &read(&old)));
        assert!(!Arc::ptr_eq(&read(&recent), &read(&recent)));

        fs::write(&old, "fn changed() {}").unwrap();
        assert_eq!(&*read(&old), "fn changed() {}");
    }

    #[test]
    fn refresh_visits_the_interned_paths_below_a_directory() {
        let dir = tempfile::tempdir().unwrap();
        let root = Utf8Path::from_path(dir.path()).unwrap().to_owned();
        fs::create_dir_all(root.join("a/b/c")).unwrap();
        fs::write(root.join("a/b/c/deep.rs"), "").unwrap();
        fs::write(root.join("a/top.rs"), "").unwrap();
        fs::write(root.join("ab.rs"), "").unwrap();
        let local = |path: &str| VfsPath::new_local(root.join(path));

        let vfs = Vfs::new();
        let deep = vfs.intern(&local("a/b/c/deep.rs"));
        let top = vfs.intern(&local("a/top.rs"));
        let sibling = vfs.intern(&local("ab.rs"));
        let events = record_events(&vfs);

        let a = vfs.file_id(&local("a"));
        assert_eq!(a, None, "intermediate directories are not interned");
        let mut refreshed = vfs.refresh_many(&[local("a")]);
        let a = vfs.file_id(&local("a")).unwrap();
        refreshed.sort_unstable();
        let mut expected = vec![a, deep, top];
        expected.sort_unstable();
        assert_eq!(refreshed, expected);
        assert!(!refreshed.contains(&sibling));
        assert_eq!(events.lock().len(), 3);

        events.lock().clear();
        fs::remove_file(root.join("a/b/c/deep.rs")).unwrap();
        assert_eq!(vfs.refresh_many(&[local("a/b/c/deep.rs")]), [deep]);
        assert_eq!(
            *events.lock(),
            [(format!("{root}/a/b/c/deep.rs"), VfsEventKind::Deleted)]
        );

        events.lock().clear();
        let refreshed = vfs.refresh_many(&[local("a/b/c/deep.rs"), local("a/b")]);
        assert_eq!(refreshed, [deep, vfs.file_id(&local("a/b")).unwrap()]);
        assert_eq!(
            *events.lock(),
            [(format!("{root}/a/b"), VfsEventKind::Changed)]
        );
        assert!(vfs.refresh_many(&[memory("/a")]).is_empty());
    }

    #[test]
    fn local_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = Utf8Path::from_path(dir.path()).unwrap().to_owned();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
        fs::write(root.join("Cargo.toml"), "").unwrap();

        let vfs = Vfs::new();
        let events = record_events(&vfs);
        let root_file = vfs.find_file(&VfsPath::new_local(&root)).unwrap();
        assert!(root_file.is_directory());
        assert_eq!(names(&root_file.children()), ["Cargo.toml", "src"]);

        let main = root_file.find_file_by_relative_path("src/main.rs").unwrap();
        assert_eq!(&*main.read_text().unwrap(), "fn main() {}");
        assert_eq!(main.length(), 12);

        let unsaved = VfsPath::new_local(root.join("src/unsaved.rs"));
        vfs.set_overlay(&unsaved, "struct S;");
        assert_eq!(
            names(&main.parent().unwrap().children()),
            ["main.rs", "unsaved.rs"]
        );
        vfs.remove_overlay(&unsaved);
        assert_eq!(names(&main.parent().unwrap().children()), ["main.rs"]);

        let lib = VfsPath::new_local(root.join("src/nested/lib.rs"));
        let lib_id = vfs.write_file(&lib, "pub fn f() {}").unwrap();
        assert_eq!(
            fs::read_to_string(root.join("src/nested/lib.rs")).unwrap(),
            "pub fn f() {}"
        );
        assert_eq!(&*vfs.read_text(lib_id).unwrap(), "pub fn f() {}");

        fs::write(root.join("src/main.rs"), "fn main() { changed(); }").unwrap();
        vfs.refresh(&VfsPath::new_local(root.join("src/main.rs")));
        assert_eq!(&*main.read_text().unwrap(), "fn main() { changed(); }");

        vfs.delete(&VfsPath::new_local(root.join("src/nested")))
            .unwrap();
        assert!(!vfs.exists(lib_id));
        assert!(matches!(vfs.read_text(lib_id), Err(VfsError::NotFound(_))));

        let nested = format!("{root}/src/nested");
        assert_eq!(
            *events.lock(),
            [
                (format!("{root}/src/unsaved.rs"), VfsEventKind::Created),
                (format!("{root}/src/unsaved.rs"), VfsEventKind::Deleted),
                (nested.clone(), VfsEventKind::Created),
                (format!("{nested}/lib.rs"), VfsEventKind::Created),
                (format!("{root}/src/main.rs"), VfsEventKind::Changed),
                (format!("{nested}/lib.rs"), VfsEventKind::Deleted),
                (nested, VfsEventKind::Deleted),
            ]
        );
    }

    #[test]
    fn concurrent_interning_is_stable() {
        let vfs = Arc::new(Vfs::new());
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let vfs = vfs.clone();
                std::thread::spawn(move || {
                    (0..100)
                        .map(|index| vfs.intern(&memory(&format!("/f{index}.rs"))))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let results: Vec<Vec<FileId>> = handles.into_iter().map(|it| it.join().unwrap()).collect();
        assert!(results.windows(2).all(|pair| pair[0] == pair[1]));
    }
}
