use std::fmt;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use dashmap::DashMap;
use indexmap::IndexMap;
use rover_base::ids::{FileId, IndexId, StubId};
use rover_base::vfs::VfsPath;
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};
use smallvec::SmallVec;
use smol_str::SmolStr;

use crate::files::DenseSlots;

/// The untyped key of an index entry.
pub type IndexKey = SmolStr;

/// The untyped value of an index entry: the stub of a stub index entry, or the encoded value
/// of a file-based index entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IndexValue(pub u32);

pub trait IndexKeyCodec: Sized {
    fn to_index_key(&self) -> IndexKey;

    fn from_index_key(key: &IndexKey) -> Option<Self>;
}

impl IndexKeyCodec for SmolStr {
    fn to_index_key(&self) -> IndexKey {
        self.clone()
    }

    fn from_index_key(key: &IndexKey) -> Option<SmolStr> {
        Some(key.clone())
    }
}

impl IndexKeyCodec for String {
    fn to_index_key(&self) -> IndexKey {
        SmolStr::new(self)
    }

    fn from_index_key(key: &IndexKey) -> Option<String> {
        Some(key.to_string())
    }
}

pub trait IndexValueCodec: Sized {
    fn to_index_value(&self) -> IndexValue;

    fn from_index_value(value: IndexValue) -> Self;
}

impl IndexValueCodec for IndexValue {
    fn to_index_value(&self) -> IndexValue {
        *self
    }

    fn from_index_value(value: IndexValue) -> IndexValue {
        value
    }
}

impl IndexValueCodec for u32 {
    fn to_index_value(&self) -> IndexValue {
        IndexValue(*self)
    }

    fn from_index_value(value: IndexValue) -> u32 {
        value.0
    }
}

impl IndexValueCodec for StubId {
    fn to_index_value(&self) -> IndexValue {
        IndexValue(self.0)
    }

    fn from_index_value(value: IndexValue) -> StubId {
        StubId(value.0)
    }
}

impl IndexValueCodec for bool {
    fn to_index_value(&self) -> IndexValue {
        IndexValue(u32::from(*self))
    }

    fn from_index_value(value: IndexValue) -> bool {
        value.0 != 0
    }
}

impl IndexValueCodec for () {
    fn to_index_value(&self) -> IndexValue {
        IndexValue(0)
    }

    fn from_index_value(_: IndexValue) {}
}

macro_rules! index_descriptor {
    ($(#[$attr:meta])* $name:ident) => {
        $(#[$attr])*
        pub struct $name<K, V> {
            pub id: IndexId,
            pub name: &'static str,
            _marker: PhantomData<fn() -> (K, V)>,
        }

        impl<K, V> $name<K, V> {
            pub const fn new(id: IndexId, name: &'static str) -> $name<K, V> {
                $name {
                    id,
                    name,
                    _marker: PhantomData,
                }
            }
        }

        impl<K, V> Clone for $name<K, V> {
            fn clone(&self) -> $name<K, V> {
                *self
            }
        }

        impl<K, V> Copy for $name<K, V> {}

        impl<K, V> fmt::Debug for $name<K, V> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name))
                    .field("id", &self.id)
                    .field("name", &self.name)
                    .finish()
            }
        }
    };
}

index_descriptor!(
    /// A stub index mapping keys of type `K` to stubs of elements of type `V`, the equivalent
    /// of IntelliJ's `StubIndexKey<K, V>`. Entries are produced by the stub indexer from
    /// [`IndexSink::occurrence`] calls.
    StubIndex
);

index_descriptor!(
    /// An index mapping keys of type `K` to values of type `V` computed from file contents,
    /// the equivalent of IntelliJ's `ID<K, V>` of a `FileBasedIndexExtension`.
    FileBasedIndex
);

/// Returned by index queries in dumb mode, the equivalent of `IndexNotReadyException`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
#[error("indices are not ready (dumb mode)")]
pub struct IndexNotReady;

/// The source root kind of a file, which decides the search scopes it belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceRootKind {
    /// A file of a workspace package.
    Workspace,
    /// A file of a dependency or of the standard library.
    Library,
    /// A file of the macro expansion file system.
    MacroExpansion,
}

/// Restricts index queries to a set of files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GlobalSearchScope {
    /// Workspace and library files, IntelliJ's `GlobalSearchScope.allScope`.
    All,
    /// Workspace files, IntelliJ's `GlobalSearchScope.projectScope`.
    Project,
    /// Workspace, library and macro expansion files, `RsWithMacrosProjectScope`.
    WithMacros,
    /// Exactly the given files.
    Files(Arc<FxHashSet<FileId>>),
}

impl GlobalSearchScope {
    pub fn files(files: impl IntoIterator<Item = FileId>) -> GlobalSearchScope {
        GlobalSearchScope::Files(Arc::new(files.into_iter().collect()))
    }

    pub fn contains(&self, file_id: FileId, kind: SourceRootKind) -> bool {
        match self {
            GlobalSearchScope::Files(files) => files.contains(&file_id),
            _ => self.contains_kind(kind) == Some(true),
        }
    }

    /// Whether the scope contains the files of `kind`, `None` for scopes made of single files.
    fn contains_kind(&self, kind: SourceRootKind) -> Option<bool> {
        match self {
            GlobalSearchScope::All => Some(kind != SourceRootKind::MacroExpansion),
            GlobalSearchScope::Project => Some(kind == SourceRootKind::Workspace),
            GlobalSearchScope::WithMacros => Some(true),
            GlobalSearchScope::Files(_) => None,
        }
    }
}

/// A single `(index, key, value)` occurrence in a file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IndexEntry {
    pub index: IndexId,
    pub key: IndexKey,
    pub value: IndexValue,
}

/// Collects the stub index entries of a file, IntelliJ's `IndexSink`.
#[derive(Debug, Default)]
pub struct IndexSink {
    entries: Vec<IndexEntry>,
}

impl IndexSink {
    pub fn new() -> IndexSink {
        IndexSink::default()
    }

    /// Records that the stub `stub_id` is indexed under `key` in `index`.
    pub fn occurrence<K: IndexKeyCodec, V>(
        &mut self,
        index: &StubIndex<K, V>,
        key: &K,
        stub_id: StubId,
    ) {
        self.entries.push(IndexEntry {
            index: index.id,
            key: key.to_index_key(),
            value: stub_id.to_index_value(),
        });
    }

    pub fn entries(&self) -> &[IndexEntry] {
        &self.entries
    }

    pub fn into_entries(self) -> Vec<IndexEntry> {
        self.entries
    }
}

/// The input of a file-based indexer.
#[derive(Debug, Clone, Copy)]
pub struct FileContent<'a> {
    pub file_id: FileId,
    pub path: &'a VfsPath,
    pub text: &'a str,
}

pub(crate) type ErasedFileIndexer =
    Arc<dyn Fn(&FileContent<'_>) -> Vec<(IndexKey, IndexValue)> + Send + Sync>;

/// Erases the types of a file-based indexer.
pub(crate) fn erase_file_indexer<K, V>(
    indexer: impl Fn(&FileContent<'_>) -> Vec<(K, V)> + Send + Sync + 'static,
) -> ErasedFileIndexer
where
    K: IndexKeyCodec,
    V: IndexValueCodec,
{
    Arc::new(move |content| {
        indexer(content)
            .iter()
            .map(|(key, value)| (key.to_index_key(), value.to_index_value()))
            .collect()
    })
}

type Values = SmallVec<[IndexValue; 2]>;

/// The source root a file was indexed in, `None` for the files indexed without one, whose
/// source root is looked up when a query needs it.
type FileRoot = Option<SourceRootKind>;

const FILE_ROOTS: [FileRoot; 4] = [
    Some(SourceRootKind::Workspace),
    Some(SourceRootKind::Library),
    Some(SourceRootKind::MacroExpansion),
    None,
];

fn root_slot(root: FileRoot) -> usize {
    match root {
        Some(SourceRootKind::Workspace) => 0,
        Some(SourceRootKind::Library) => 1,
        Some(SourceRootKind::MacroExpansion) => 2,
        None => 3,
    }
}

/// The files an index query sees: the files of `scope`, where `source_root` gives the source
/// roots of the files indexed without one.
pub struct IndexScope<'a, F> {
    scope: &'a GlobalSearchScope,
    source_root: F,
}

impl<'a, F: Fn(FileId) -> SourceRootKind> IndexScope<'a, F> {
    pub fn new(scope: &'a GlobalSearchScope, source_root: F) -> IndexScope<'a, F> {
        IndexScope { scope, source_root }
    }

    fn accepts(&self, file_id: FileId, root: FileRoot) -> bool {
        match self.scope {
            GlobalSearchScope::Files(files) => files.contains(&file_id),
            scope => scope.contains(file_id, root.unwrap_or_else(|| (self.source_root)(file_id))),
        }
    }

    /// Whether the scope contains all files indexed in `root`, `None` if that depends on the
    /// file.
    fn accepts_root(&self, root: FileRoot) -> Option<bool> {
        self.scope.contains_kind(root?)
    }
}

const MAX_SMALL_BUCKET: usize = 16;
const MIN_LARGE_BUCKET: usize = 8;

#[derive(Debug, Clone)]
enum BucketFiles {
    Small(SmallVec<[(FileId, FileRoot, Values); 4]>),
    Large(FxHashMap<FileId, (FileRoot, Values)>),
}

/// The files and values of one key of an index, with the source root each file was indexed
/// in and the number of files per source root.
#[derive(Debug, Clone)]
struct IndexBucket {
    files: BucketFiles,
    roots: [u32; FILE_ROOTS.len()],
}

impl IndexBucket {
    fn new() -> IndexBucket {
        IndexBucket {
            files: BucketFiles::Small(SmallVec::new()),
            roots: [0; FILE_ROOTS.len()],
        }
    }

    fn len(&self) -> usize {
        match &self.files {
            BucketFiles::Small(files) => files.len(),
            BucketFiles::Large(files) => files.len(),
        }
    }

    /// Adds or replaces the values of `file_id`, returning the source root it was indexed in
    /// before.
    fn insert(&mut self, file_id: FileId, root: FileRoot, values: Values) -> Option<FileRoot> {
        let old = match &mut self.files {
            BucketFiles::Small(files) => {
                if let Some(slot) = files.iter_mut().find(|(it, ..)| *it == file_id) {
                    Some(std::mem::replace(slot, (file_id, root, values)).1)
                } else {
                    files.push((file_id, root, values));
                    if files.len() > MAX_SMALL_BUCKET {
                        self.files = BucketFiles::Large(
                            files
                                .drain(..)
                                .map(|(file_id, root, values)| (file_id, (root, values)))
                                .collect(),
                        );
                    }
                    None
                }
            }
            BucketFiles::Large(files) => {
                files.insert(file_id, (root, values)).map(|(root, _)| root)
            }
        };
        if let Some(old) = old {
            self.roots[root_slot(old)] -= 1;
        }
        self.roots[root_slot(root)] += 1;
        old
    }

    /// Removes `file_id`, returning the source root it was indexed in.
    fn remove(&mut self, file_id: FileId) -> Option<FileRoot> {
        let root = match &mut self.files {
            BucketFiles::Small(files) => {
                let position = files.iter().position(|(it, ..)| *it == file_id)?;
                files.remove(position).1
            }
            BucketFiles::Large(files) => {
                let (root, _) = files.remove(&file_id)?;
                if files.len() < MIN_LARGE_BUCKET {
                    self.files = BucketFiles::Small(
                        files
                            .drain()
                            .map(|(file_id, (root, values))| (file_id, root, values))
                            .collect(),
                    );
                }
                root
            }
        };
        self.roots[root_slot(root)] -= 1;
        Some(root)
    }

    /// Moves `file_id` to the source root `root`, returning the one it was indexed in.
    fn set_root(&mut self, file_id: FileId, root: FileRoot) -> Option<FileRoot> {
        let slot = match &mut self.files {
            BucketFiles::Small(files) => &mut files.iter_mut().find(|(it, ..)| *it == file_id)?.1,
            BucketFiles::Large(files) => &mut files.get_mut(&file_id)?.0,
        };
        let old = std::mem::replace(slot, root);
        self.roots[root_slot(old)] -= 1;
        self.roots[root_slot(root)] += 1;
        Some(old)
    }

    fn values(&self, file_id: FileId) -> Option<&Values> {
        match &self.files {
            BucketFiles::Small(files) => files
                .iter()
                .find(|(it, ..)| *it == file_id)
                .map(|(.., values)| values),
            BucketFiles::Large(files) => files.get(&file_id).map(|(_, values)| values),
        }
    }

    fn for_each<'a>(&'a self, mut f: impl FnMut(FileId, FileRoot, &'a Values)) {
        match &self.files {
            BucketFiles::Small(files) => files
                .iter()
                .for_each(|(file_id, root, values)| f(*file_id, *root, values)),
            BucketFiles::Large(files) => files
                .iter()
                .for_each(|(file_id, (root, values))| f(*file_id, *root, values)),
        }
    }

    fn any_file(&self, mut f: impl FnMut(FileId, FileRoot) -> bool) -> bool {
        match &self.files {
            BucketFiles::Small(files) => files.iter().any(|(file_id, root, _)| f(*file_id, *root)),
            BucketFiles::Large(files) => {
                files.iter().any(|(file_id, (root, _))| f(*file_id, *root))
            }
        }
    }

    /// Whether at least one file of the bucket is in `scope`, decided by the source roots of
    /// the files unless the scope is made of single files or some files have no source root.
    fn matches_scope<F: Fn(FileId) -> SourceRootKind>(&self, scope: &IndexScope<'_, F>) -> bool {
        let mut by_file = false;
        for (root, count) in FILE_ROOTS.into_iter().zip(self.roots) {
            if count == 0 {
                continue;
            }
            match scope.accepts_root(root) {
                Some(true) => return true,
                Some(false) => {}
                None => by_file = true,
            }
        }
        by_file && self.any_file(|file_id, root| scope.accepts(file_id, root))
    }
}

/// The inverted map of one index.
#[derive(Default)]
struct Partition {
    buckets: DashMap<IndexKey, IndexBucket, FxBuildHasher>,
    /// The number of workspace files per key, so that the keys of the project scope are found
    /// without visiting the keys of libraries.
    workspace_keys: DashMap<IndexKey, u32, FxBuildHasher>,
    /// The number of `(key, file)` entries of files indexed without a source root.
    unclassified: AtomicUsize,
}

impl Partition {
    fn insert(&self, key: IndexKey, file_id: FileId, root: FileRoot, values: Values) {
        let old = self
            .buckets
            .entry(key.clone())
            .or_insert_with(IndexBucket::new)
            .insert(file_id, root, values);
        if let Some(old) = old {
            self.count(&key, old, false);
        }
        self.count(&key, root, true);
    }

    fn remove(&self, key: IndexKey, file_id: FileId) {
        let (key, removed) = {
            let dashmap::Entry::Occupied(mut bucket) = self.buckets.entry(key) else {
                return;
            };
            let removed = bucket.get_mut().remove(file_id);
            if bucket.get().len() == 0 {
                (bucket.remove_entry().0, removed)
            } else {
                (bucket.key().clone(), removed)
            }
        };
        if let Some(root) = removed {
            self.count(&key, root, false);
        }
    }

    fn set_root(&self, key: &IndexKey, file_id: FileId, root: FileRoot) {
        let old = self
            .buckets
            .get_mut(key)
            .and_then(|mut bucket| bucket.set_root(file_id, root));
        if let Some(old) = old {
            self.count(key, old, false);
            self.count(key, root, true);
        }
    }

    /// Counts an entry of a file of `root` with `key` in or out. Never called with a bucket
    /// locked, so that the keys can be visited by queries that look up buckets.
    fn count(&self, key: &IndexKey, root: FileRoot, added: bool) {
        match root {
            Some(SourceRootKind::Workspace) if added => {
                *self.workspace_keys.entry(key.clone()).or_insert(0) += 1;
            }
            Some(SourceRootKind::Workspace) => {
                if let dashmap::Entry::Occupied(mut count) = self.workspace_keys.entry(key.clone())
                {
                    *count.get_mut() -= 1;
                    if *count.get() == 0 {
                        count.remove();
                    }
                }
            }
            None if added => {
                self.unclassified.fetch_add(1, Ordering::Relaxed);
            }
            None => {
                self.unclassified.fetch_sub(1, Ordering::Relaxed);
            }
            Some(_) => {}
        }
    }

    fn clear(&self) {
        self.buckets.clear();
        self.workspace_keys.clear();
        self.unclassified.store(0, Ordering::Relaxed);
    }
}

/// The storage of all stub and file-based indices: per index, an inverted map from keys to the
/// files and values with that key, plus a forward map from every file to its keys so that
/// re-indexing a file touches only its own entries.
#[derive(Default)]
pub struct IndexStorage {
    partitions: DenseSlots<OnceLock<Partition>>,
    forward: DashMap<FileId, Box<[(IndexId, IndexKey)]>, FxBuildHasher>,
}

impl IndexStorage {
    pub fn new() -> IndexStorage {
        IndexStorage::default()
    }

    fn partition(&self, index: IndexId) -> Option<&Partition> {
        self.partitions.get(u32::from(index.0))?.get()
    }

    fn partition_or_insert(&self, index: IndexId) -> &Partition {
        self.partitions
            .get_or_alloc(u32::from(index.0))
            .get_or_init(Partition::default)
    }

    fn partitions(&self) -> impl Iterator<Item = &Partition> {
        self.partitions.iter().filter_map(OnceLock::get)
    }

    /// Replaces all entries of `file_id`, a file of `source_root`, with `entries`.
    pub fn update_file_in(
        &self,
        file_id: FileId,
        source_root: SourceRootKind,
        entries: Vec<IndexEntry>,
    ) {
        self.update(file_id, Some(source_root), entries);
    }

    /// Replaces all entries of `file_id` with `entries`. Queries look up the source root of
    /// the file when they need it.
    pub fn update_file(&self, file_id: FileId, entries: Vec<IndexEntry>) {
        self.update(file_id, None, entries);
    }

    fn update(&self, file_id: FileId, root: FileRoot, entries: Vec<IndexEntry>) {
        self.remove_file(file_id);
        if entries.is_empty() {
            return;
        }
        let mut grouped: IndexMap<(IndexId, IndexKey), Values, FxBuildHasher> = IndexMap::default();
        for entry in entries {
            let values = grouped.entry((entry.index, entry.key)).or_default();
            if !values.contains(&entry.value) {
                values.push(entry.value);
            }
        }
        let keys: Box<[(IndexId, IndexKey)]> = grouped.keys().cloned().collect();
        for ((index, key), values) in grouped {
            self.partition_or_insert(index)
                .insert(key, file_id, root, values);
        }
        self.forward.insert(file_id, keys);
    }

    pub fn remove_file(&self, file_id: FileId) {
        let Some((_, keys)) = self.forward.remove(&file_id) else {
            return;
        };
        for (index, key) in keys.into_vec() {
            if let Some(partition) = self.partition(index) {
                partition.remove(key, file_id);
            }
        }
    }

    /// Moves the entries of `file_id` to the source root `source_root`.
    pub fn set_source_root(&self, file_id: FileId, source_root: SourceRootKind) {
        let Some(keys) = self.forward.get(&file_id) else {
            return;
        };
        for (index, key) in keys.iter() {
            if let Some(partition) = self.partition(*index) {
                partition.set_root(key, file_id, Some(source_root));
            }
        }
    }

    /// The values of `key` in `index` from all files in `scope`, ordered by file.
    pub fn get<F: Fn(FileId) -> SourceRootKind>(
        &self,
        index: IndexId,
        key: &IndexKey,
        scope: &IndexScope<'_, F>,
    ) -> Vec<(FileId, IndexValue)> {
        let Some(bucket) = self.partition(index).and_then(|it| it.buckets.get(key)) else {
            return Vec::new();
        };
        let mut files: Vec<(FileId, &Values)> = Vec::with_capacity(bucket.len());
        bucket.for_each(|file_id, root, values| {
            if scope.accepts(file_id, root) {
                files.push((file_id, values));
            }
        });
        files.sort_unstable_by_key(|(file_id, _)| *file_id);
        files
            .into_iter()
            .flat_map(|(file_id, values)| values.iter().map(move |value| (file_id, *value)))
            .collect()
    }

    /// Feeds the keys of `index` that occur in at least one file in `scope` to `processor`, in
    /// no particular order, until it returns `false`. Returns whether all keys were processed.
    ///
    /// `processor` must not modify the indices.
    pub fn process_keys<F: Fn(FileId) -> SourceRootKind>(
        &self,
        index: IndexId,
        scope: &IndexScope<'_, F>,
        mut processor: impl FnMut(&IndexKey) -> bool,
    ) -> bool {
        let Some(partition) = self.partition(index) else {
            return true;
        };
        if matches!(scope.scope, GlobalSearchScope::Project)
            && partition.unclassified.load(Ordering::Relaxed) == 0
        {
            return partition
                .workspace_keys
                .iter()
                .all(|entry| processor(entry.key()));
        }
        partition
            .buckets
            .iter()
            .all(|entry| !entry.value().matches_scope(scope) || processor(entry.key()))
    }

    /// The keys of `index` that occur in at least one file in `scope`, sorted.
    pub fn all_keys<F: Fn(FileId) -> SourceRootKind>(
        &self,
        index: IndexId,
        scope: &IndexScope<'_, F>,
    ) -> Vec<IndexKey> {
        let mut keys = Vec::new();
        self.process_keys(index, scope, |key| {
            keys.push(key.clone());
            true
        });
        keys.sort_unstable();
        keys
    }

    /// The keys and values of `index` in `file_id`, in indexing order.
    pub fn file_entries(
        &self,
        index: IndexId,
        file_id: FileId,
    ) -> Vec<(IndexKey, Vec<IndexValue>)> {
        let Some(partition) = self.partition(index) else {
            return Vec::new();
        };
        let Some(keys) = self.forward.get(&file_id) else {
            return Vec::new();
        };
        keys.iter()
            .filter(|(it, _)| *it == index)
            .filter_map(|(_, key)| {
                let bucket = partition.buckets.get(key)?;
                let values = bucket.values(file_id)?.to_vec();
                Some((key.clone(), values))
            })
            .collect()
    }

    pub fn indexed_files(&self) -> Vec<FileId> {
        let mut files: Vec<FileId> = self.forward.iter().map(|entry| *entry.key()).collect();
        files.sort_unstable();
        files
    }

    pub fn key_count(&self) -> usize {
        self.partitions().map(|it| it.buckets.len()).sum()
    }

    pub fn clear(&self) {
        self.partitions().for_each(Partition::clear);
        self.forward.clear();
    }
}

impl fmt::Debug for IndexStorage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IndexStorage")
            .field("keys", &self.key_count())
            .field("files", &self.forward.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: StubIndex<SmolStr, ()> = StubIndex::new(IndexId(1), "names");
    const IMPLS: StubIndex<String, ()> = StubIndex::new(IndexId(2), "impls");

    fn entries(f: impl FnOnce(&mut IndexSink)) -> Vec<IndexEntry> {
        let mut sink = IndexSink::new();
        f(&mut sink);
        sink.into_entries()
    }

    fn in_scope(scope: &GlobalSearchScope) -> IndexScope<'_, impl Fn(FileId) -> SourceRootKind> {
        IndexScope::new(scope, |_| SourceRootKind::Library)
    }

    fn get(storage: &IndexStorage, index: IndexId, key: &str) -> Vec<(FileId, IndexValue)> {
        storage.get(
            index,
            &SmolStr::new(key),
            &in_scope(&GlobalSearchScope::WithMacros),
        )
    }

    fn keys(storage: &IndexStorage, scope: &GlobalSearchScope) -> Vec<IndexKey> {
        storage.all_keys(NAMES.id, &in_scope(scope))
    }

    fn bucket(storage: &IndexStorage, key: &str) -> IndexBucket {
        storage
            .partition(NAMES.id)
            .unwrap()
            .buckets
            .get(key)
            .unwrap()
            .clone()
    }

    #[test]
    fn add_update_delete() {
        let storage = IndexStorage::new();
        let (a, b) = (FileId(1), FileId(2));
        storage.update_file(
            a,
            entries(|sink| {
                sink.occurrence(&NAMES, &SmolStr::new("foo"), StubId(1));
                sink.occurrence(&NAMES, &SmolStr::new("foo"), StubId(4));
                sink.occurrence(&NAMES, &SmolStr::new("foo"), StubId(1));
                sink.occurrence(&IMPLS, &String::from("foo"), StubId(2));
            }),
        );
        storage.update_file(
            b,
            entries(|sink| sink.occurrence(&NAMES, &SmolStr::new("foo"), StubId(3))),
        );
        assert_eq!(
            get(&storage, NAMES.id, "foo"),
            [(a, IndexValue(1)), (a, IndexValue(4)), (b, IndexValue(3))]
        );
        assert_eq!(get(&storage, IMPLS.id, "foo"), [(a, IndexValue(2))]);

        storage.update_file(
            a,
            entries(|sink| sink.occurrence(&NAMES, &SmolStr::new("bar"), StubId(1))),
        );
        assert_eq!(get(&storage, NAMES.id, "foo"), [(b, IndexValue(3))]);
        assert_eq!(get(&storage, NAMES.id, "bar"), [(a, IndexValue(1))]);
        assert!(get(&storage, IMPLS.id, "foo").is_empty());
        assert_eq!(
            keys(&storage, &GlobalSearchScope::WithMacros),
            ["bar", "foo"]
        );
        assert_eq!(keys(&storage, &GlobalSearchScope::files([a])), ["bar"]);

        storage.remove_file(b);
        assert!(get(&storage, NAMES.id, "foo").is_empty());
        assert_eq!(storage.key_count(), 1);
        storage.remove_file(a);
        assert_eq!(storage.key_count(), 0);
        assert!(storage.indexed_files().is_empty());
    }

    #[test]
    fn buckets_grow_and_shrink() {
        let storage = IndexStorage::new();
        let key = SmolStr::new("common");
        for file in 0..40 {
            storage.update_file_in(
                FileId(file),
                if file % 2 == 0 {
                    SourceRootKind::Workspace
                } else {
                    SourceRootKind::Library
                },
                entries(|sink| sink.occurrence(&NAMES, &key, StubId(file))),
            );
        }
        let found = storage.get(NAMES.id, &key, &in_scope(&GlobalSearchScope::Project));
        assert_eq!(found.len(), 20);
        assert!(found.windows(2).all(|pair| pair[0].0 < pair[1].0));
        let large = bucket(&storage, &key);
        assert!(matches!(large.files, BucketFiles::Large(_)));
        assert_eq!(large.roots, [20, 20, 0, 0]);
        for file in 0..35 {
            storage.remove_file(FileId(file));
        }
        let small = bucket(&storage, &key);
        assert!(matches!(small.files, BucketFiles::Small(_)));
        assert_eq!(small.roots, [2, 3, 0, 0]);
        assert_eq!(
            storage
                .get(NAMES.id, &key, &in_scope(&GlobalSearchScope::All))
                .len(),
            5
        );
        assert_eq!(
            storage.file_entries(NAMES.id, FileId(39)),
            [(key.clone(), vec![IndexValue(39)])]
        );
    }

    #[test]
    fn keys_by_source_root() {
        let storage = IndexStorage::new();
        let (workspace, library, expansion, unknown) = (FileId(1), FileId(2), FileId(3), FileId(4));
        let names = |names: &[&str]| {
            entries(|sink| {
                for (index, name) in names.iter().enumerate() {
                    sink.occurrence(&NAMES, &SmolStr::new(name), StubId(index as u32));
                }
            })
        };
        storage.update_file_in(workspace, SourceRootKind::Workspace, names(&["a", "b"]));
        storage.update_file_in(library, SourceRootKind::Library, names(&["b", "c"]));
        storage.update_file_in(expansion, SourceRootKind::MacroExpansion, names(&["d"]));
        assert_eq!(keys(&storage, &GlobalSearchScope::Project), ["a", "b"]);
        assert_eq!(keys(&storage, &GlobalSearchScope::All), ["a", "b", "c"]);
        assert_eq!(
            keys(&storage, &GlobalSearchScope::WithMacros),
            ["a", "b", "c", "d"]
        );
        assert_eq!(
            keys(&storage, &GlobalSearchScope::files([library])),
            ["b", "c"]
        );

        let mut visited = 0;
        let completed =
            storage.process_keys(NAMES.id, &in_scope(&GlobalSearchScope::WithMacros), |_| {
                visited += 1;
                visited < 2
            });
        assert!(!completed);
        assert_eq!(visited, 2);

        storage.update_file(unknown, names(&["e"]));
        let resolved = |file_id| {
            if file_id == unknown {
                SourceRootKind::Workspace
            } else {
                SourceRootKind::Library
            }
        };
        let project = GlobalSearchScope::Project;
        assert_eq!(
            storage.all_keys(NAMES.id, &IndexScope::new(&project, resolved)),
            ["a", "b", "e"]
        );
        assert_eq!(keys(&storage, &project), ["a", "b"]);

        storage.set_source_root(library, SourceRootKind::Workspace);
        storage.set_source_root(workspace, SourceRootKind::MacroExpansion);
        storage.remove_file(unknown);
        assert_eq!(keys(&storage, &project), ["b", "c"]);
        assert_eq!(keys(&storage, &GlobalSearchScope::All), ["b", "c"]);
        storage.update_file_in(library, SourceRootKind::Workspace, names(&["c"]));
        assert_eq!(keys(&storage, &project), ["c"]);
        storage.clear();
        assert!(keys(&storage, &GlobalSearchScope::WithMacros).is_empty());
        assert_eq!(storage.key_count(), 0);
    }

    #[test]
    fn scopes() {
        let file = FileId(1);
        assert!(GlobalSearchScope::All.contains(file, SourceRootKind::Library));
        assert!(!GlobalSearchScope::All.contains(file, SourceRootKind::MacroExpansion));
        assert!(!GlobalSearchScope::Project.contains(file, SourceRootKind::Library));
        assert!(GlobalSearchScope::WithMacros.contains(file, SourceRootKind::MacroExpansion));
        let files = GlobalSearchScope::files([file]);
        assert!(files.contains(file, SourceRootKind::Library));
        assert!(!files.contains(FileId(2), SourceRootKind::Workspace));
    }
}
