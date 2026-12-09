use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use dashmap::DashMap;
use indexmap::IndexMap;
use rover_base::ids::{FileId, IndexId, StubId};
use rover_base::vfs::VfsPath;
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};
use smallvec::SmallVec;
use smol_str::SmolStr;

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
            GlobalSearchScope::All => kind != SourceRootKind::MacroExpansion,
            GlobalSearchScope::Project => kind == SourceRootKind::Workspace,
            GlobalSearchScope::WithMacros => true,
            GlobalSearchScope::Files(files) => files.contains(&file_id),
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

const MAX_SMALL_BUCKET: usize = 16;
const MIN_LARGE_BUCKET: usize = 8;

/// The files and values of one `(index, key)` pair.
#[derive(Debug, Clone)]
enum IndexBucket {
    Small(SmallVec<[(FileId, Values); 4]>),
    Large(FxHashMap<FileId, Values>),
}

impl IndexBucket {
    fn new() -> IndexBucket {
        IndexBucket::Small(SmallVec::new())
    }

    fn len(&self) -> usize {
        match self {
            IndexBucket::Small(files) => files.len(),
            IndexBucket::Large(files) => files.len(),
        }
    }

    fn insert(&mut self, file_id: FileId, values: Values) {
        match self {
            IndexBucket::Small(files) => {
                if let Some(slot) = files.iter_mut().find(|(it, _)| *it == file_id) {
                    slot.1 = values;
                    return;
                }
                files.push((file_id, values));
                if files.len() > MAX_SMALL_BUCKET {
                    *self = IndexBucket::Large(files.drain(..).collect());
                }
            }
            IndexBucket::Large(files) => {
                files.insert(file_id, values);
            }
        }
    }

    fn remove(&mut self, file_id: FileId) {
        match self {
            IndexBucket::Small(files) => files.retain(|(it, _)| *it != file_id),
            IndexBucket::Large(files) => {
                files.remove(&file_id);
                if files.len() < MIN_LARGE_BUCKET {
                    *self = IndexBucket::Small(files.drain().collect());
                }
            }
        }
    }

    fn values(&self, file_id: FileId) -> Option<&Values> {
        match self {
            IndexBucket::Small(files) => files
                .iter()
                .find(|(it, _)| *it == file_id)
                .map(|(_, values)| values),
            IndexBucket::Large(files) => files.get(&file_id),
        }
    }

    fn for_each<'a>(&'a self, mut f: impl FnMut(FileId, &'a Values)) {
        match self {
            IndexBucket::Small(files) => files.iter().for_each(|(file, values)| f(*file, values)),
            IndexBucket::Large(files) => files.iter().for_each(|(file, values)| f(*file, values)),
        }
    }

    fn any_file(&self, mut f: impl FnMut(FileId) -> bool) -> bool {
        match self {
            IndexBucket::Small(files) => files.iter().any(|(file, _)| f(*file)),
            IndexBucket::Large(files) => files.keys().any(|file| f(*file)),
        }
    }
}

/// The storage of all stub and file-based indices: an inverted map from `(index, key)` to the
/// files and values with that key, plus a forward map from every file to its keys so that
/// re-indexing a file touches only its own entries.
#[derive(Default)]
pub struct IndexStorage {
    inverted: DashMap<(IndexId, IndexKey), IndexBucket, FxBuildHasher>,
    forward: DashMap<FileId, Box<[(IndexId, IndexKey)]>, FxBuildHasher>,
}

impl IndexStorage {
    pub fn new() -> IndexStorage {
        IndexStorage::default()
    }

    /// Replaces all entries of `file_id` with `entries`.
    pub fn update_file(&self, file_id: FileId, entries: Vec<IndexEntry>) {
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
        for (key, values) in grouped {
            self.inverted
                .entry(key)
                .or_insert_with(IndexBucket::new)
                .insert(file_id, values);
        }
        self.forward.insert(file_id, keys);
    }

    pub fn remove_file(&self, file_id: FileId) {
        let Some((_, keys)) = self.forward.remove(&file_id) else {
            return;
        };
        for key in keys.into_vec() {
            if let dashmap::Entry::Occupied(mut bucket) = self.inverted.entry(key) {
                bucket.get_mut().remove(file_id);
                if bucket.get().len() == 0 {
                    bucket.remove();
                }
            }
        }
    }

    /// The values of `key` in `index` from all files accepted by `filter`, ordered by file.
    pub fn get(
        &self,
        index: IndexId,
        key: &IndexKey,
        filter: impl Fn(FileId) -> bool,
    ) -> Vec<(FileId, IndexValue)> {
        let Some(bucket) = self.inverted.get(&(index, key.clone())) else {
            return Vec::new();
        };
        let mut files: Vec<(FileId, &Values)> = Vec::with_capacity(bucket.len());
        bucket.for_each(|file_id, values| {
            if filter(file_id) {
                files.push((file_id, values));
            }
        });
        files.sort_unstable_by_key(|(file_id, _)| *file_id);
        files
            .into_iter()
            .flat_map(|(file_id, values)| values.iter().map(move |value| (file_id, *value)))
            .collect()
    }

    /// The keys of `index` that occur in at least one file accepted by `filter`, sorted.
    pub fn all_keys(&self, index: IndexId, filter: impl Fn(FileId) -> bool) -> Vec<IndexKey> {
        let mut keys: Vec<IndexKey> = self
            .inverted
            .iter()
            .filter(|entry| entry.key().0 == index && entry.value().any_file(&filter))
            .map(|entry| entry.key().1.clone())
            .collect();
        keys.sort_unstable();
        keys
    }

    /// The keys and values of `index` in `file_id`, in indexing order.
    pub fn file_entries(
        &self,
        index: IndexId,
        file_id: FileId,
    ) -> Vec<(IndexKey, Vec<IndexValue>)> {
        let Some(keys) = self.forward.get(&file_id) else {
            return Vec::new();
        };
        keys.iter()
            .filter(|(it, _)| *it == index)
            .filter_map(|key| {
                let bucket = self.inverted.get(key)?;
                let values = bucket.values(file_id)?.to_vec();
                Some((key.1.clone(), values))
            })
            .collect()
    }

    pub fn indexed_files(&self) -> Vec<FileId> {
        let mut files: Vec<FileId> = self.forward.iter().map(|entry| *entry.key()).collect();
        files.sort_unstable();
        files
    }

    pub fn key_count(&self) -> usize {
        self.inverted.len()
    }

    pub fn clear(&self) {
        self.inverted.clear();
        self.forward.clear();
    }
}

impl fmt::Debug for IndexStorage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IndexStorage")
            .field("keys", &self.inverted.len())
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

    fn get(storage: &IndexStorage, index: IndexId, key: &str) -> Vec<(FileId, IndexValue)> {
        storage.get(index, &SmolStr::new(key), |_| true)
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
        assert_eq!(storage.all_keys(NAMES.id, |_| true), ["bar", "foo"]);
        assert_eq!(storage.all_keys(NAMES.id, |file| file == a), ["bar"]);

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
            storage.update_file(
                FileId(file),
                entries(|sink| sink.occurrence(&NAMES, &key, StubId(file))),
            );
        }
        let found = storage.get(NAMES.id, &key, |file| file.0 % 2 == 0);
        assert_eq!(found.len(), 20);
        assert!(found.windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert!(matches!(
            *storage.inverted.get(&(NAMES.id, key.clone())).unwrap(),
            IndexBucket::Large(_)
        ));
        for file in 0..35 {
            storage.remove_file(FileId(file));
        }
        assert!(matches!(
            *storage.inverted.get(&(NAMES.id, key.clone())).unwrap(),
            IndexBucket::Small(_)
        ));
        assert_eq!(storage.get(NAMES.id, &key, |_| true).len(), 5);
        assert_eq!(
            storage.file_entries(NAMES.id, FileId(39)),
            [(key.clone(), vec![IndexValue(39)])]
        );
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
