//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/util/THashMapBase.kt

use std::borrow::Borrow;
use std::fmt;
use std::hash::Hash;

/// The fraction of the key table that may be occupied before it grows.
const DEFAULT_LOAD_FACTOR: f32 = 0.5;

/// The number of entries the key table is sized for when the first key is inserted.
const DEFAULT_INITIAL_CAPACITY: usize = 10;

/// The value storage of a [`THashMapBase`]: arrays parallel to the key table of the map, so that
/// each map can choose a compact representation of its values.
pub trait THashMapValues {
    /// The value type accepted by the map.
    type Value;

    /// The value type returned by the map; values may be stored in an encoded form and be
    /// decoded on access, so this need not be a reference.
    type ValueRef<'a>
    where
        Self: 'a;

    fn get_value_at_index(&self, index: usize) -> Option<Self::ValueRef<'_>>;

    /// Stores `value` at `index` and returns the value previously stored there.
    fn set_value_at_index(&mut self, index: usize, value: Self::Value) -> Option<Self::Value>;

    /// Replaces the arrays with empty ones of `capacity` slots.
    fn create_new_arrays(&mut self, capacity: usize);

    /// Replaces the arrays with empty ones of `new_capacity` slots, moving the value at
    /// `old_index` to `new_index` for every `(new_index, old_index)` of `moves`.
    fn rehash(&mut self, new_capacity: usize, moves: &[(usize, usize)]);
}

/// A slot of the key table found for a key being inserted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InsertionIndex {
    /// The key is absent and may be stored at this free slot.
    Free(usize),
    /// The key is already stored at this slot.
    Occupied(usize),
}

/// An open addressing hash map (a copy of trove's `THashMap`) whose values are kept by a
/// [`THashMapValues`] storage. Deletion is not supported.
#[derive(Clone)]
pub struct THashMapBase<K, S> {
    keys: Box<[Option<K>]>,
    size: usize,
    free: usize,
    max_size: usize,
    values: S,
}

impl<K, S> THashMapBase<K, S> {
    /// An empty map; the key table is allocated on the first insertion.
    pub(crate) fn with_values(values: S) -> Self {
        THashMapBase {
            keys: Box::default(),
            size: 0,
            free: 0,
            max_size: 0,
            values,
        }
    }

    pub(crate) fn values_storage(&self) -> &S {
        &self.values
    }

    pub(crate) fn values_storage_mut(&mut self) -> &mut S {
        &mut self.values
    }

    pub fn size(&self) -> usize {
        self.size
    }

    pub fn is_empty(&self) -> bool {
        self.size == 0
    }

    pub fn keys(&self) -> THashMapKeys<'_, K> {
        THashMapKeys {
            keys: &self.keys,
            index: self.keys.len(),
        }
    }

    pub fn values(&self) -> THashMapValuesIter<'_, K, S> {
        THashMapValuesIter {
            entries: self.entries(),
        }
    }

    pub fn entries(&self) -> THashMapEntries<'_, K, S> {
        THashMapEntries {
            keys: &self.keys,
            values: &self.values,
            index: self.keys.len(),
        }
    }

    /// The number of slots of the key table.
    pub(crate) fn capacity(&self) -> usize {
        self.keys.len()
    }

    /// Stores `key` at a slot returned as [`InsertionIndex::Free`] by
    /// [`THashMapBase::insertion_index`].
    pub(crate) fn set_key_at_index(&mut self, index: usize, key: K) {
        self.keys[index] = Some(key);
    }
}

impl<K: Hash + Eq, S: THashMapValues> THashMapBase<K, S> {
    pub fn put(&mut self, key: K, value: S::Value) -> Option<S::Value> {
        todo!()
    }

    /// Inserts `value` unless `key` is already present, in which case the stored value is
    /// returned and the map is left unchanged.
    pub fn put_if_absent(&mut self, key: K, value: S::Value) -> Option<S::ValueRef<'_>> {
        todo!()
    }

    pub fn get<Q>(&self, key: &Q) -> Option<S::ValueRef<'_>>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        todo!()
    }

    pub fn get_or_default<'a, Q>(
        &'a self,
        key: &Q,
        default_value: S::ValueRef<'a>,
    ) -> S::ValueRef<'a>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.get(key).unwrap_or(default_value)
    }

    pub fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.index(key).is_some()
    }

    pub fn put_all(&mut self, from: impl IntoIterator<Item = (K, S::Value)>) {
        todo!()
    }

    /// Grows the key table so that `desired_capacity` more entries fit without rehashing.
    pub fn ensure_capacity(&mut self, desired_capacity: usize) {
        todo!()
    }

    /// The slot of `key`, or `None` if it is absent.
    pub(crate) fn index<Q>(&self, key: &Q) -> Option<usize>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        todo!()
    }

    /// The slot `key` is stored at or should be inserted to, allocating the key table if it is
    /// not allocated yet.
    pub(crate) fn insertion_index(&mut self, key: &K) -> InsertionIndex {
        todo!()
    }

    /// Updates the bookkeeping after a key was stored at a free slot, growing the table when
    /// needed. Keys are never removed, so a free slot is always used.
    pub(crate) fn post_insert_hook(&mut self) {
        todo!()
    }

    /// Allocates the key and value tables for `initial_capacity` entries and returns the
    /// capacity of the new tables.
    fn set_up(&mut self, initial_capacity: usize) -> usize {
        todo!()
    }

    /// Moves every key to a key table of `new_capacity` slots and lets the value storage move
    /// the values accordingly.
    fn rehash(&mut self, new_capacity: usize) {
        todo!()
    }

    fn compute_max_size(&mut self, capacity: usize) {
        todo!()
    }
}

impl<K, S> fmt::Debug for THashMapBase<K, S>
where
    K: fmt::Debug,
    S: THashMapValues,
    for<'a> S::ValueRef<'a>: fmt::Debug,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.entries()).finish()
    }
}

impl<'a, K, S: THashMapValues> IntoIterator for &'a THashMapBase<K, S> {
    type Item = (&'a K, S::ValueRef<'a>);
    type IntoIter = THashMapEntries<'a, K, S>;

    fn into_iter(self) -> Self::IntoIter {
        self.entries()
    }
}

/// Visits the occupied slots of a key table from the last one to the first one.
fn next_occupied_index<K>(keys: &[Option<K>], index: &mut usize) -> Option<usize> {
    while *index > 0 {
        *index -= 1;
        if keys[*index].is_some() {
            return Some(*index);
        }
    }
    None
}

pub struct THashMapKeys<'a, K> {
    keys: &'a [Option<K>],
    index: usize,
}

impl<'a, K> Iterator for THashMapKeys<'a, K> {
    type Item = &'a K;

    fn next(&mut self) -> Option<&'a K> {
        let index = next_occupied_index(self.keys, &mut self.index)?;
        self.keys[index].as_ref()
    }
}

pub struct THashMapEntries<'a, K, S> {
    keys: &'a [Option<K>],
    values: &'a S,
    index: usize,
}

impl<'a, K, S: THashMapValues> Iterator for THashMapEntries<'a, K, S> {
    type Item = (&'a K, S::ValueRef<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        let index = next_occupied_index(self.keys, &mut self.index)?;
        let key = self.keys[index].as_ref()?;
        let value = self
            .values
            .get_value_at_index(index)
            .expect("invariant: every occupied slot has a value");
        Some((key, value))
    }
}

pub struct THashMapValuesIter<'a, K, S> {
    entries: THashMapEntries<'a, K, S>,
}

impl<'a, K, S: THashMapValues> Iterator for THashMapValuesIter<'a, K, S> {
    type Item = S::ValueRef<'a>;

    fn next(&mut self) -> Option<S::ValueRef<'a>> {
        self.entries.next().map(|(_, value)| value)
    }
}
