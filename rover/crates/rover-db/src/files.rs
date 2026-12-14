use std::fmt;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use parking_lot::{Mutex, RwLock};
use rover_base::constants::is_rust_file;
use rover_base::ids::FileId;
use rover_base::text::LineIndex;
use rover_base::vfs::VfsPath;
use rover_syntax::parser::{Parse, RsFile, decode_file_tree, encode_file_tree, parse_file};
use rover_syntax::red::SyntaxNode;
use rover_syntax::toml_syntax::{TomlFile, parse_toml_file};
use rustc_hash::FxHashSet;

use crate::cache::drop_in_background;
use crate::index::SourceRootKind;
use crate::persistent::{PersistentCache, content_hash};
use crate::stubs::{
    PersistentStubCache, PrebuiltStubsFn, SharedStubCache, StubBuilderFn, StubTree,
};

/// The language of a file, decided by its extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileKind {
    Rust,
    Toml,
    Other,
}

impl FileKind {
    pub fn of(path: &VfsPath) -> FileKind {
        if is_rust_file(path) {
            FileKind::Rust
        } else if path.extension() == Some("toml") {
            FileKind::Toml
        } else {
            FileKind::Other
        }
    }
}

/// The database's view of one file: its text and everything lazily derived from it.
pub struct FileData {
    file_id: FileId,
    path: VfsPath,
    kind: FileKind,
    source_root: SourceRootKind,
    text: Arc<str>,
    indexed: bool,
    ephemeral: bool,
    line_index: OnceLock<Arc<LineIndex>>,
    /// Dropped by [`FileStore`] when the file was not used for a while, see
    /// [`FileStore::set_max_loaded_asts`].
    rust: RwLock<Option<Parse<RsFile>>>,
    toml: OnceLock<TomlFile>,
    stub: OnceLock<Option<Arc<StubTree>>>,
    /// The [`FileStore`] clock when the syntax tree was last accessed.
    last_access: AtomicU64,
}

impl FileData {
    pub fn new(
        file_id: FileId,
        path: VfsPath,
        source_root: SourceRootKind,
        text: Arc<str>,
    ) -> FileData {
        FileData {
            file_id,
            kind: FileKind::of(&path),
            path,
            source_root,
            text,
            indexed: false,
            ephemeral: false,
            line_index: OnceLock::new(),
            rust: RwLock::new(None),
            toml: OnceLock::new(),
            stub: OnceLock::new(),
            last_access: AtomicU64::new(0),
        }
    }

    /// A file that exists only in the database: it has no contents in the VFS and is never
    /// indexed. Its `stub` is already known.
    pub(crate) fn new_ephemeral(
        file_id: FileId,
        path: VfsPath,
        source_root: SourceRootKind,
        text: Arc<str>,
        stub: Option<Arc<StubTree>>,
    ) -> FileData {
        let data = FileData {
            ephemeral: true,
            ..FileData::new(file_id, path, source_root, text)
        };
        if stub.is_some() {
            data.set_stub(stub);
        }
        data
    }

    pub fn is_ephemeral(&self) -> bool {
        self.ephemeral
    }

    pub fn file_id(&self) -> FileId {
        self.file_id
    }

    pub fn path(&self) -> &VfsPath {
        &self.path
    }

    pub fn kind(&self) -> FileKind {
        self.kind
    }

    pub fn source_root(&self) -> SourceRootKind {
        self.source_root
    }

    pub fn text(&self) -> &Arc<str> {
        &self.text
    }

    /// Whether the file's index entries are up to date. Files loaded on first access are not
    /// indexed until a change reloads them.
    pub fn is_indexed(&self) -> bool {
        self.indexed
    }

    pub(crate) fn mark_indexed(mut self) -> FileData {
        self.indexed = true;
        self
    }

    pub fn line_index(&self) -> Arc<LineIndex> {
        self.line_index
            .get_or_init(|| Arc::new(LineIndex::new(&self.text)))
            .clone()
    }

    pub fn is_ast_loaded(&self) -> bool {
        self.rust.read().is_some() || self.toml.get().is_some()
    }

    /// The parsed Rust file, and whether it was parsed by this call. Library files are taken
    /// from and stored in the persistent syntax cache.
    fn rust_parse(
        &self,
        syntax_cache: &RwLock<Option<Arc<PersistentSyntaxCache>>>,
    ) -> Option<(Parse<RsFile>, bool)> {
        if self.kind != FileKind::Rust {
            return None;
        }
        if let Some(parse) = &*self.rust.read() {
            return Some((parse.clone(), false));
        }
        let mut rust = self.rust.write();
        if let Some(parse) = &*rust {
            return Some((parse.clone(), false));
        }
        let cache = (self.source_root == SourceRootKind::Library && !self.ephemeral)
            .then(|| syntax_cache.read().clone())
            .flatten();
        let parse = match cache {
            Some(cache) => cache.parse(&self.text, self.file_id),
            None => parse_file(&self.text, self.file_id),
        };
        *rust = Some(parse.clone());
        Some((parse, true))
    }

    /// Whether [`FileStore`] may drop the syntax tree to save memory: the trees of macro
    /// expansions and of files that exist only in the database carry state that cannot be
    /// restored by parsing them again.
    fn is_ast_evictable(&self) -> bool {
        self.kind == FileKind::Rust
            && !self.ephemeral
            && self.source_root != SourceRootKind::MacroExpansion
    }

    fn touch(&self, now: u64) {
        if self.last_access.load(Ordering::Relaxed) != now {
            self.last_access.store(now, Ordering::Relaxed);
        }
    }

    pub(crate) fn toml_file(&self) -> Option<&TomlFile> {
        if self.kind != FileKind::Toml {
            return None;
        }
        Some(
            self.toml
                .get_or_init(|| parse_toml_file(&self.text, self.file_id)),
        )
    }

    pub(crate) fn loaded_rust_tree(&self) -> Option<SyntaxNode> {
        self.rust.read().as_ref().map(Parse::syntax_node)
    }

    pub(crate) fn set_rust_parse(&self, parse: Parse<RsFile>) {
        self.rust.write().get_or_insert(parse);
    }

    pub(crate) fn set_stub(&self, stub: Option<Arc<StubTree>>) {
        let _ = self.stub.set(stub);
    }

    /// The stub tree of the file if it was built already, or found not to exist.
    pub(crate) fn built_stub(&self) -> Option<Option<Arc<StubTree>>> {
        self.stub.get().cloned()
    }

    /// The stub tree of the file, provided by `prebuilt` or built with `builder` from the loaded
    /// tree or from a parse that is dropped right away. Stubs of files other than macro
    /// expansions are shared through `shared`, and stubs of library files are also persisted
    /// in `persistent`.
    pub(crate) fn stub(
        &self,
        builder: Option<&StubBuilderFn>,
        shared: Option<&SharedStubCache>,
        prebuilt: Option<&PrebuiltStubsFn>,
        persistent: Option<&PersistentStubCache>,
    ) -> Option<Arc<StubTree>> {
        if let Some(stub) = self.stub.get() {
            return stub.clone();
        }
        let builder = builder?;
        if self.kind != FileKind::Rust {
            return None;
        }
        self.stub
            .get_or_init(|| {
                if self.loaded_rust_tree().is_none()
                    && let Some(stub) = prebuilt.and_then(|it| it(&self.path, &self.text))
                {
                    return Some(stub);
                }
                let parse_and_build = || {
                    let root = self
                        .loaded_rust_tree()
                        .unwrap_or_else(|| parse_file(&self.text, self.file_id).syntax_node());
                    builder(self.file_id, &root).map(Arc::new)
                };
                let build = || match persistent {
                    Some(persistent) if self.source_root == SourceRootKind::Library => {
                        persistent.get_or_build(&self.text, parse_and_build)
                    }
                    _ => parse_and_build(),
                };
                match shared {
                    Some(shared) if self.source_root != SourceRootKind::MacroExpansion => {
                        shared.get_or_build(&self.path, &self.text, build)
                    }
                    _ => build(),
                }
            })
            .clone()
    }

    /// A copy sharing everything but the syntax trees.
    fn without_ast(&self) -> FileData {
        FileData {
            file_id: self.file_id,
            path: self.path.clone(),
            kind: self.kind,
            source_root: self.source_root,
            text: self.text.clone(),
            indexed: self.indexed,
            ephemeral: self.ephemeral,
            line_index: self.line_index.clone(),
            rust: RwLock::new(None),
            toml: OnceLock::new(),
            stub: self.stub.clone(),
            last_access: AtomicU64::new(0),
        }
    }
}

impl fmt::Debug for FileData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileData")
            .field("file_id", &self.file_id)
            .field("path", &self.path)
            .field("kind", &self.kind)
            .field("source_root", &self.source_root)
            .field("len", &self.text.len())
            .field("ast_loaded", &self.is_ast_loaded())
            .finish()
    }
}

/// The syntax trees of library files kept in a [`PersistentCache`] across restarts, keyed by the
/// hash of the file text: decoding a tree takes a fraction of the time parsing the file takes,
/// which matters for the large files of the standard library the first time documentation or
/// navigation needs one of them. Registered with [`crate::RoverDb::set_persistent_syntax_cache`].
#[derive(Debug)]
pub struct PersistentSyntaxCache {
    cache: Arc<PersistentCache>,
    /// The number of trees added in this session, which are kept in memory until the cache is
    /// saved.
    added: AtomicUsize,
}

/// Bounds the memory taken by the trees added to a [`PersistentSyntaxCache`] in a session.
const MAX_ADDED_TREES: usize = 512;

impl PersistentSyntaxCache {
    pub fn new(cache: Arc<PersistentCache>) -> PersistentSyntaxCache {
        PersistentSyntaxCache {
            cache,
            added: AtomicUsize::new(0),
        }
    }

    pub fn cache(&self) -> &Arc<PersistentCache> {
        &self.cache
    }

    /// The parse of the file `file_id` with `text`, decoded from the cache or parsed and stored
    /// in the cache.
    pub fn parse(&self, text: &str, file_id: FileId) -> Parse<RsFile> {
        let key = content_hash(text.as_bytes());
        if let Some(parse) = self
            .cache
            .get(key, |bytes| decode_file_tree(text, file_id, bytes))
        {
            return parse;
        }
        let parse = parse_file(text, file_id);
        if self.added.fetch_add(1, Ordering::Relaxed) < MAX_ADDED_TREES {
            self.cache.insert(key, encode_file_tree(&parse));
        }
        parse
    }
}

/// Decides whether the full syntax tree of a file may be materialized.
pub type AstLoadFilter = Arc<dyn Fn(FileId) -> bool + Send + Sync>;

/// Fails tests that load the syntax tree of a file whose stubs should have sufficed, the
/// equivalent of `PsiManagerEx.setAssertOnFileLoadingFilter`.
#[derive(Default)]
pub struct AstLoadGuard {
    allowed: RwLock<Option<AstLoadFilter>>,
}

impl AstLoadGuard {
    /// Only files accepted by `allowed` may have their syntax tree accessed; `None` allows all.
    pub fn set_filter(&self, allowed: Option<AstLoadFilter>) {
        *self.allowed.write() = allowed;
    }

    pub fn is_allowed(&self, file_id: FileId) -> bool {
        self.allowed
            .read()
            .as_ref()
            .is_none_or(|allowed| allowed(file_id))
    }

    /// Panics if the syntax tree of `file_id` must not be accessed.
    pub fn check(&self, file_id: FileId, path: &VfsPath) {
        if !self.is_allowed(file_id) {
            panic!("Access to tree elements not allowed. path='{path}'");
        }
    }
}

impl fmt::Debug for AstLoadGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AstLoadGuard")
            .field("active", &self.allowed.read().is_some())
            .finish()
    }
}

const FIRST_SEGMENT_BITS: u32 = 6;
const SEGMENTS: usize = (u32::BITS - FIRST_SEGMENT_BITS + 1) as usize;

/// A slot for every `u32` index, allocated on first use in segments of doubling size: finding
/// the slot of an index takes neither hashing nor locking, and slots never move.
pub(crate) struct DenseSlots<T> {
    segments: [OnceLock<Box<[T]>>; SEGMENTS],
}

impl<T> Default for DenseSlots<T> {
    fn default() -> DenseSlots<T> {
        DenseSlots {
            segments: std::array::from_fn(|_| OnceLock::new()),
        }
    }
}

impl<T: Default> DenseSlots<T> {
    /// The segment of the slot of `index` and the offset of the slot in the segment.
    fn position(index: u32) -> (usize, usize) {
        let index = u64::from(index) + (1 << FIRST_SEGMENT_BITS);
        let segment = index.ilog2() - FIRST_SEGMENT_BITS;
        let offset = index - (1 << (segment + FIRST_SEGMENT_BITS));
        (segment as usize, offset as usize)
    }

    /// The slot of `index`, `None` if no slot of its segment was used yet.
    pub(crate) fn get(&self, index: u32) -> Option<&T> {
        let (segment, offset) = DenseSlots::<T>::position(index);
        Some(&self.segments[segment].get()?[offset])
    }

    pub(crate) fn get_or_alloc(&self, index: u32) -> &T {
        let (segment, offset) = DenseSlots::<T>::position(index);
        let slots = self.segments[segment].get_or_init(|| {
            let len = 1usize << (segment as u32 + FIRST_SEGMENT_BITS);
            (0..len).map(|_| T::default()).collect()
        });
        &slots[offset]
    }

    /// The allocated slots in the order of their indices.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &T> {
        self.segments
            .iter()
            .filter_map(OnceLock::get)
            .flat_map(|slots| slots.iter())
    }
}

type FileSlot = RwLock<Option<Arc<FileData>>>;

/// The default of [`FileStore::set_max_loaded_asts`].
pub(crate) const DEFAULT_MAX_LOADED_ASTS: usize = 128;

/// All files known to the database, in a slot per [`FileId`].
pub struct FileStore {
    files: DenseSlots<FileSlot>,
    len: AtomicUsize,
    ast_load_guard: AstLoadGuard,
    /// The files whose evictable syntax trees may be loaded.
    loaded_asts: Mutex<FxHashSet<FileId>>,
    max_loaded_asts: AtomicUsize,
    /// Advanced whenever a syntax tree is loaded, orders the accesses of the trees.
    ast_clock: AtomicU64,
    syntax_cache: RwLock<Option<Arc<PersistentSyntaxCache>>>,
}

impl Default for FileStore {
    fn default() -> FileStore {
        FileStore {
            files: DenseSlots::default(),
            len: AtomicUsize::new(0),
            ast_load_guard: AstLoadGuard::default(),
            loaded_asts: Mutex::new(FxHashSet::default()),
            max_loaded_asts: AtomicUsize::new(DEFAULT_MAX_LOADED_ASTS),
            ast_clock: AtomicU64::new(0),
            syntax_cache: RwLock::new(None),
        }
    }
}

impl FileStore {
    pub fn new() -> FileStore {
        FileStore::default()
    }

    /// Bounds the number of loaded Rust syntax trees: once it is exceeded, the trees of the
    /// least recently used quarter of the files are dropped. They are parsed again when
    /// needed, which gives nodes with the same identity, see `NodeKey`. The trees of macro
    /// expansions and of files that exist only in the database are never dropped.
    pub fn set_max_loaded_asts(&self, max: usize) {
        self.max_loaded_asts.store(max.max(1), Ordering::Relaxed);
        self.evict_asts_if_needed();
    }

    /// Accounts for the syntax tree of `data` that was just loaded.
    fn ast_loaded(&self, data: &FileData) {
        if !data.is_ast_evictable() {
            return;
        }
        data.touch(self.ast_clock.fetch_add(1, Ordering::Relaxed) + 1);
        let is_new = self.loaded_asts.lock().insert(data.file_id);
        if is_new {
            self.evict_asts_if_needed();
        }
    }

    fn evict_asts_if_needed(&self) {
        let max = self.max_loaded_asts.load(Ordering::Relaxed);
        let mut loaded = self.loaded_asts.lock();
        if loaded.len() <= max {
            return;
        }
        let mut accesses: Vec<(u64, FileId)> = Vec::with_capacity(loaded.len());
        loaded.retain(|&file_id| {
            let access = self.with(file_id, |data| {
                data.rust
                    .read()
                    .is_some()
                    .then(|| data.last_access.load(Ordering::Relaxed))
            });
            match access.flatten() {
                Some(access) => {
                    accesses.push((access, file_id));
                    true
                }
                None => false,
            }
        });
        let excess = accesses.len().saturating_sub(max - max / 4);
        if accesses.len() <= max || excess == 0 {
            return;
        }
        accesses.select_nth_unstable_by_key(excess - 1, |(access, _)| *access);
        let mut evicted = Vec::with_capacity(excess);
        for &(_, file_id) in &accesses[..excess] {
            loaded.remove(&file_id);
            if let Some(Some(parse)) = self.with(file_id, |data| data.rust.write().take()) {
                evicted.push(parse);
            }
        }
        drop(loaded);
        drop_in_background(evicted);
    }

    fn slot(&self, file_id: FileId) -> Option<&FileSlot> {
        self.files.get(file_id.0)
    }

    pub fn get(&self, file_id: FileId) -> Option<Arc<FileData>> {
        self.slot(file_id)?.read().clone()
    }

    /// Applies `f` to the data of `file_id` without taking a reference to it: shared data of
    /// hot files is accessed by many threads at once.
    pub fn with<R>(&self, file_id: FileId, f: impl FnOnce(&FileData) -> R) -> Option<R> {
        self.slot(file_id)?.read().as_deref().map(f)
    }

    pub fn contains(&self, file_id: FileId) -> bool {
        self.slot(file_id).is_some_and(|slot| slot.read().is_some())
    }

    pub fn len(&self) -> usize {
        self.len.load(Ordering::Relaxed)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn file_ids(&self) -> Vec<FileId> {
        self.files
            .iter()
            .filter_map(|slot| slot.read().as_ref().map(|data| data.file_id))
            .collect()
    }

    pub fn ast_load_guard(&self) -> &AstLoadGuard {
        &self.ast_load_guard
    }

    pub fn set_persistent_syntax_cache(&self, cache: Option<Arc<PersistentSyntaxCache>>) {
        *self.syntax_cache.write() = cache;
    }

    pub fn persistent_syntax_cache(&self) -> Option<Arc<PersistentSyntaxCache>> {
        self.syntax_cache.read().clone()
    }

    pub(crate) fn insert(&self, data: Arc<FileData>) -> Option<Arc<FileData>> {
        let has_ast = data.rust.read().is_some();
        let tracked = data.clone();
        let old = self
            .files
            .get_or_alloc(data.file_id.0)
            .write()
            .replace(data);
        if old.is_none() {
            self.len.fetch_add(1, Ordering::Relaxed);
        }
        if has_ast {
            self.ast_loaded(&tracked);
        }
        old
    }

    pub(crate) fn remove(&self, file_id: FileId) -> Option<Arc<FileData>> {
        let old = self.slot(file_id)?.write().take();
        if old.is_some() {
            self.len.fetch_sub(1, Ordering::Relaxed);
        }
        old
    }

    /// Inserts `data` unless the file is already known, returning the stored data.
    pub(crate) fn get_or_insert(&self, data: FileData) -> Arc<FileData> {
        let slot = self.files.get_or_alloc(data.file_id.0);
        if let Some(stored) = &*slot.read() {
            return stored.clone();
        }
        let mut slot = slot.write();
        if let Some(stored) = &*slot {
            return stored.clone();
        }
        self.len.fetch_add(1, Ordering::Relaxed);
        slot.insert(Arc::new(data)).clone()
    }

    /// The parsed Rust file, subject to the [`AstLoadGuard`].
    pub fn parse_rust(&self, file_id: FileId) -> Option<Parse<RsFile>> {
        let data = self.get(file_id)?;
        if data.kind() != FileKind::Rust {
            return None;
        }
        self.ast_load_guard.check(file_id, data.path());
        let (parse, parsed_now) = data.rust_parse(&self.syntax_cache)?;
        if parsed_now {
            self.ast_loaded(&data);
        } else {
            data.touch(self.ast_clock.load(Ordering::Relaxed));
        }
        Some(parse)
    }

    /// The parsed TOML file, subject to the [`AstLoadGuard`].
    pub fn parse_toml(&self, file_id: FileId) -> Option<TomlFile> {
        let data = self.get(file_id)?;
        if data.kind() != FileKind::Toml {
            return None;
        }
        self.ast_load_guard.check(file_id, data.path());
        data.toml_file().cloned()
    }

    pub fn is_ast_loaded(&self, file_id: FileId) -> bool {
        self.with(file_id, FileData::is_ast_loaded).unwrap_or(false)
    }

    /// Drops the syntax trees of `file_id`, keeping its text and stubs.
    pub fn unload_ast(&self, file_id: FileId) {
        let Some(slot) = self.slot(file_id) else {
            return;
        };
        let mut slot = slot.write();
        if let Some(data) = &mut *slot
            && data.is_ast_loaded()
        {
            *data = Arc::new(data.without_ast());
        }
    }
}

impl fmt::Debug for FileStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileStore")
            .field("len", &self.len())
            .field("ast_load_guard", &self.ast_load_guard)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{self, AssertUnwindSafe};

    use super::*;

    #[test]
    fn library_trees_come_from_the_persistent_syntax_cache() {
        let dir = tempfile::tempdir().unwrap();
        let fingerprint = rover_base::stdext::HashCode::compute("syntax");
        let text = "/// Docs.\npub fn f() -> u8 { 1 }\nstruct S;\n";
        let parse = |source_root, cache: &Arc<PersistentSyntaxCache>| {
            let store = FileStore::new();
            store.set_persistent_syntax_cache(Some(cache.clone()));
            let file_id = FileId(1);
            store.insert(Arc::new(FileData::new(
                file_id,
                VfsPath::new_memory("/lib.rs"),
                source_root,
                text.into(),
            )));
            store.parse_rust(file_id).unwrap()
        };
        let open = || {
            Arc::new(PersistentSyntaxCache::new(Arc::new(PersistentCache::open(
                dir.path(),
                "syntax",
                fingerprint,
            ))))
        };

        let cache = open();
        parse(SourceRootKind::Workspace, &cache);
        assert_eq!(cache.cache().stats().added, 0);
        let parsed = parse(SourceRootKind::Library, &cache);
        assert_eq!(cache.cache().stats().added, 1);
        assert!(cache.cache().save().unwrap());

        let reopened = open();
        let decoded = parse(SourceRootKind::Library, &reopened);
        assert_eq!(reopened.cache().stats().hits, 1);
        assert!(decoded.green() == parsed.green());
        assert_eq!(decoded.syntax_node().text(), text);
    }

    fn store_with(path: &str, text: &str) -> (FileStore, FileId) {
        let store = FileStore::new();
        let file_id = FileId(1);
        store.insert(Arc::new(FileData::new(
            file_id,
            VfsPath::new_memory(path),
            SourceRootKind::Workspace,
            text.into(),
        )));
        (store, file_id)
    }

    #[test]
    fn lazy_trees() {
        let (store, file) = store_with("/main.rs", "fn main() {}\n");
        assert!(!store.is_ast_loaded(file));
        let parse = store.parse_rust(file).unwrap();
        assert_eq!(parse.syntax_node().text(), "fn main() {}\n");
        assert_eq!(parse.syntax_node().file_id(), Some(file));
        assert!(store.is_ast_loaded(file));
        assert!(store.parse_toml(file).is_none());
        assert_eq!(store.get(file).unwrap().line_index().line_count(), 2);
        store.unload_ast(file);
        assert!(!store.is_ast_loaded(file));

        let (store, file) = store_with("/Cargo.toml", "[package]\nname = \"a\"\n");
        assert!(store.parse_rust(file).is_none());
        assert_eq!(store.parse_toml(file).unwrap().tables().count(), 1);
    }

    #[test]
    fn least_recently_used_trees_are_dropped() {
        let store = FileStore::new();
        let file = |id: u32, source_root| {
            FileData::new(
                FileId(id),
                VfsPath::new_memory(&format!("/{id}.rs")),
                source_root,
                format!("struct S{id};").into(),
            )
        };
        for id in 0..8 {
            store.insert(Arc::new(file(id, SourceRootKind::Workspace)));
        }
        store.insert(Arc::new(file(8, SourceRootKind::MacroExpansion)));
        store.set_max_loaded_asts(4);

        let hot = store.parse_rust(FileId(0)).unwrap();
        store.parse_rust(FileId(8)).unwrap();
        for id in 1..8 {
            store.parse_rust(FileId(id)).unwrap();
            store.parse_rust(FileId(0)).unwrap();
        }
        let loaded: Vec<u32> = (0..9)
            .filter(|&id| store.is_ast_loaded(FileId(id)))
            .collect();
        assert_eq!(loaded, [0, 5, 6, 7, 8]);
        assert!(store.loaded_asts.lock().len() <= 4);

        let reparsed = store.parse_rust(FileId(1)).unwrap();
        assert_eq!(reparsed.syntax_node().text(), "struct S1;");
        assert_eq!(
            store.parse_rust(FileId(0)).unwrap().syntax_node(),
            hot.syntax_node()
        );
    }

    fn data(file_id: FileId) -> FileData {
        FileData::new(
            file_id,
            VfsPath::new_memory(&format!("/{}.rs", file_id.0)),
            SourceRootKind::Library,
            "struct S;".into(),
        )
    }

    #[test]
    fn dense_slots() {
        let position = DenseSlots::<FileSlot>::position;
        assert_eq!(position(0), (0, 0));
        assert_eq!(position(63), (0, 63));
        assert_eq!(position(64), (1, 0));
        assert_eq!(position(191), (1, 127));
        assert_eq!(position(192), (2, 0));
        assert_eq!(position(u32::MAX), (SEGMENTS - 1, 63));

        let store = FileStore::new();
        let ids = [0, 5, 63, 64, 192, 100_000].map(FileId);
        for file_id in ids.into_iter().rev() {
            assert!(store.insert(Arc::new(data(file_id))).is_none());
        }
        assert_eq!(store.len(), ids.len());
        assert_eq!(store.file_ids(), ids);
        assert!(!store.contains(FileId(1)));
        assert!(store.get(FileId(4_000_000)).is_none());
        assert_eq!(
            store.with(FileId(192), FileData::file_id),
            Some(FileId(192))
        );
        assert!(store.insert(Arc::new(data(FileId(5)))).is_some());
        assert_eq!(store.len(), ids.len());
        assert!(store.remove(FileId(64)).is_some());
        assert!(store.remove(FileId(64)).is_none());
        assert!(store.remove(FileId(4_000_000)).is_none());
        assert_eq!(store.len(), ids.len() - 1);
        assert!(!store.contains(FileId(64)));
    }

    #[test]
    fn concurrent_loads() {
        let store = FileStore::new();
        let loaded: Vec<Vec<Arc<FileData>>> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        (0..5000)
                            .map(|it| {
                                let file_id = FileId(it * 7);
                                if let Some(root) = store.with(file_id, FileData::source_root) {
                                    assert_eq!(root, SourceRootKind::Library);
                                }
                                store.get_or_insert(data(file_id))
                            })
                            .collect()
                    })
                })
                .collect();
            threads.into_iter().map(|it| it.join().unwrap()).collect()
        });
        assert_eq!(store.len(), 5000);
        for files in &loaded[1..] {
            assert!(files.iter().zip(&loaded[0]).all(|(a, b)| Arc::ptr_eq(a, b)));
        }
    }

    #[test]
    fn ast_load_guard() {
        let (store, file) = store_with("/lib.rs", "struct S;");
        store
            .ast_load_guard()
            .set_filter(Some(Arc::new(move |it| it != file)));
        let result = panic::catch_unwind(AssertUnwindSafe(|| store.parse_rust(file)));
        let message = *result.unwrap_err().downcast::<String>().unwrap();
        assert_eq!(
            message,
            "Access to tree elements not allowed. path='memory:///lib.rs'"
        );
        assert!(!store.is_ast_loaded(file));
        store.ast_load_guard().set_filter(None);
        assert!(store.parse_rust(file).is_some());
    }
}
