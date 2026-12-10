//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/util/THashMapBase.kt

use std::borrow::Borrow;
use std::fmt;
use std::hash::{BuildHasher, Hash};

use rustc_hash::FxBuildHasher;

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
        match self.insertion_index(&key) {
            InsertionIndex::Occupied(index) => {
                self.keys[index] = Some(key);
                self.values.set_value_at_index(index, value)
            }
            InsertionIndex::Free(index) => {
                self.keys[index] = Some(key);
                self.values.set_value_at_index(index, value);
                self.post_insert_hook();
                None
            }
        }
    }

    /// Inserts `value` unless `key` is already present, in which case the stored value is
    /// returned and the map is left unchanged.
    pub fn put_if_absent(&mut self, key: K, value: S::Value) -> Option<S::ValueRef<'_>> {
        match self.insertion_index(&key) {
            InsertionIndex::Occupied(index) => self.values.get_value_at_index(index),
            InsertionIndex::Free(index) => {
                self.keys[index] = Some(key);
                self.values.set_value_at_index(index, value);
                self.post_insert_hook();
                None
            }
        }
    }

    pub fn get<Q>(&self, key: &Q) -> Option<S::ValueRef<'_>>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let index = self.index(key)?;
        self.values.get_value_at_index(index)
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
        let from = from.into_iter();
        self.ensure_capacity(from.size_hint().0);
        for (key, value) in from {
            self.put(key, value);
        }
    }

    /// Grows the key table so that `desired_capacity` more entries fit without rehashing.
    pub fn ensure_capacity(&mut self, desired_capacity: usize) {
        if desired_capacity > self.max_size - self.size {
            let wanted =
                ((desired_capacity + self.size) as f32 / DEFAULT_LOAD_FACTOR).ceil() as usize;
            self.rehash(next_prime(wanted.max(self.size + 1) + 1));
            self.compute_max_size(self.capacity());
        }
    }

    /// The slot of `key`, or `None` if it is absent.
    pub(crate) fn index<Q>(&self, key: &Q) -> Option<usize>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        if self.keys.is_empty() {
            return None;
        }
        let length = self.keys.len();
        let hash = hash_of(key);
        let mut index = hash % length;
        let probe = 1 + hash % (length - 2);
        for _ in 0..length {
            match &self.keys[index] {
                None => return None,
                Some(stored) if stored.borrow() == key => return Some(index),
                Some(_) => index = step_back(index, probe, length),
            }
        }
        None
    }

    /// The slot `key` is stored at or should be inserted to, allocating the key table if it is
    /// not allocated yet.
    pub(crate) fn insertion_index(&mut self, key: &K) -> InsertionIndex {
        if self.keys.is_empty() {
            self.set_up(DEFAULT_INITIAL_CAPACITY);
        }
        let length = self.keys.len();
        let hash = hash_of(key);
        let mut index = hash % length;
        let probe = 1 + hash % (length - 2);
        loop {
            match &self.keys[index] {
                None => return InsertionIndex::Free(index),
                Some(stored) if stored == key => return InsertionIndex::Occupied(index),
                Some(_) => index = step_back(index, probe, length),
            }
        }
    }

    /// Updates the bookkeeping after a key was stored at a free slot, growing the table when
    /// needed. Keys are never removed, so a free slot is always used.
    pub(crate) fn post_insert_hook(&mut self) {
        self.free -= 1;
        self.size += 1;
        if self.size > self.max_size || self.free == 0 {
            let new_capacity = if self.size > self.max_size {
                next_prime(self.capacity() << 1)
            } else {
                self.capacity()
            };
            self.rehash(new_capacity);
            self.compute_max_size(self.capacity());
        }
    }

    /// Allocates the key and value tables for `initial_capacity` entries and returns the
    /// capacity of the new tables.
    fn set_up(&mut self, initial_capacity: usize) -> usize {
        let capacity = next_prime(initial_capacity);
        self.compute_max_size(capacity);
        self.keys = std::iter::repeat_with(|| None).take(capacity).collect();
        self.values.create_new_arrays(capacity);
        capacity
    }

    /// Moves every key to a key table of `new_capacity` slots and lets the value storage move
    /// the values accordingly.
    fn rehash(&mut self, new_capacity: usize) {
        let old_keys = std::mem::replace(
            &mut self.keys,
            std::iter::repeat_with(|| None).take(new_capacity).collect(),
        );
        let mut moves = Vec::with_capacity(self.size);
        for (old_index, key) in old_keys.into_vec().into_iter().enumerate().rev() {
            let Some(key) = key else { continue };
            match self.insertion_index(&key) {
                InsertionIndex::Free(new_index) => {
                    self.keys[new_index] = Some(key);
                    moves.push((new_index, old_index));
                }
                InsertionIndex::Occupied(_) => {
                    panic!("object contract violation: equal keys stored in one map")
                }
            }
        }
        self.values.rehash(new_capacity, &moves);
    }

    /// Shrinks the tables to the smallest capacity holding the current entries, for maps that
    /// are not expected to grow anymore. Empty maps release their tables.
    pub fn compact(&mut self) {
        if self.size == 0 {
            self.keys = Box::default();
            self.values.create_new_arrays(0);
            self.free = 0;
            self.max_size = 0;
            return;
        }
        let capacity = next_prime((self.size as f32 / DEFAULT_LOAD_FACTOR).ceil() as usize + 1);
        if capacity < self.capacity() {
            self.rehash(capacity);
            self.compute_max_size(capacity);
        }
    }

    fn compute_max_size(&mut self, capacity: usize) {
        self.max_size = (capacity - 1).min((capacity as f32 * DEFAULT_LOAD_FACTOR) as usize);
        self.free = capacity - self.size;
    }
}

fn hash_of<Q: Hash + ?Sized>(key: &Q) -> usize {
    FxBuildHasher.hash_one(key) as usize & (usize::MAX >> 1)
}

fn step_back(index: usize, probe: usize, length: usize) -> usize {
    match index.checked_sub(probe) {
        Some(index) => index,
        None => index + length - probe,
    }
}

/// The smallest prime that is not less than `n` (and at least 5, so that double hashing probes
/// are well defined).
fn next_prime(n: usize) -> usize {
    let is_prime = |candidate: usize| {
        candidate % 2 != 0
            && (3..)
                .step_by(2)
                .take_while(|d| d * d <= candidate)
                .all(|d| candidate % d != 0)
    };
    (n.max(5)..)
        .find(|&candidate| is_prime(candidate))
        .expect("a prime exists for every usize in practice")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct VecValues(Vec<Option<u32>>);

    impl THashMapValues for VecValues {
        type Value = u32;
        type ValueRef<'a> = u32;

        fn get_value_at_index(&self, index: usize) -> Option<u32> {
            self.0[index]
        }

        fn set_value_at_index(&mut self, index: usize, value: u32) -> Option<u32> {
            self.0[index].replace(value)
        }

        fn create_new_arrays(&mut self, capacity: usize) {
            self.0 = vec![None; capacity];
        }

        fn rehash(&mut self, new_capacity: usize, moves: &[(usize, usize)]) {
            let mut new = vec![None; new_capacity];
            for &(new_index, old_index) in moves {
                new[new_index] = self.0[old_index];
            }
            self.0 = new;
        }
    }

    #[test]
    fn put_get_and_grow() {
        let mut map = THashMapBase::with_values(VecValues::default());
        assert_eq!(map.get(&1), None);
        for i in 0..1000u32 {
            assert_eq!(map.put(i, i * 2), None);
        }
        assert_eq!(map.size(), 1000);
        assert_eq!(map.put(7, 1), Some(14));
        assert_eq!(map.put_if_absent(7, 5), Some(1));
        assert_eq!(map.put_if_absent(2000, 5), None);
        assert_eq!(map.get(&2000), Some(5));
        assert!(map.contains_key(&999) && !map.contains_key(&1001));
        assert_eq!(map.keys().count(), 1001);
        assert_eq!(
            map.values().map(u64::from).sum::<u64>(),
            999 * 1000 - 14 + 1 + 5
        );
    }

    #[test]
    fn compact_shrinks_tables_and_keeps_entries() {
        let mut map = THashMapBase::with_values(VecValues::default());
        for i in 0..3u32 {
            map.put(i, i);
        }
        let capacity = map.capacity();
        map.compact();
        assert!(map.capacity() < capacity);
        assert_eq!(map.capacity(), 7);
        assert_eq!(map.values.0.len(), 7);
        assert!((0..3u32).all(|i| map.get(&i) == Some(i)));
        assert_eq!(map.put(3, 3), None);
        assert_eq!(map.put(4, 4), None);
        assert_eq!(map.size(), 5);
        assert!((0..5u32).all(|i| map.get(&i) == Some(i)));

        let mut empty = THashMapBase::<u32, _>::with_values(VecValues::default());
        empty.compact();
        assert_eq!(empty.capacity(), 0);
        assert_eq!(empty.put(1, 2), None);
        assert_eq!(empty.get(&1), Some(2));
    }

    #[test]
    fn put_all_ensures_capacity() {
        let mut map = THashMapBase::with_values(VecValues::default());
        map.put_all((0..100u32).map(|i| (i, i)));
        assert_eq!(map.size(), 100);
        assert!((0..100).all(|i| map.get(&i) == Some(i)));
    }
}
