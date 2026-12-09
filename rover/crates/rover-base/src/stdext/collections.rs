//! Ported from intellij-rust: src/main/kotlin/org/rust/stdext/Collections.kt

use std::borrow::Borrow;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hash};
use std::iter::Peekable;

use indexmap::IndexMap;
use indexmap::map::Entry;
use rustc_hash::{FxBuildHasher, FxHashMap};

pub fn optimize_list<T>(mut list: Vec<T>) -> Vec<T> {
    list.shrink_to_fit();
    list
}

pub fn replace_trivial_map<K: Eq + Hash, V, S: BuildHasher>(
    mut map: HashMap<K, V, S>,
) -> HashMap<K, V, S> {
    map.shrink_to_fit();
    map
}

const INT_MAX_POWER_OF_TWO: usize = (i32::MAX / 2 + 1) as usize;

/// The capacity of a map with a 0.75 load factor that holds `expected_size` entries without
/// rehashing.
pub fn map_capacity(expected_size: usize) -> usize {
    if expected_size < 3 {
        return expected_size + 1;
    }
    if expected_size < INT_MAX_POWER_OF_TWO {
        return expected_size + expected_size / 3;
    }
    i32::MAX as usize
}

pub fn new_hash_map_with_expected_size<K, V>(size: usize) -> FxHashMap<K, V> {
    FxHashMap::with_capacity_and_hasher(size, FxBuildHasher)
}

pub const fn make_bit_mask(bit_to_set: u32) -> u32 {
    1 << bit_to_set
}

/// Pairs the values of both maps that share a key, in the iteration order of `map1`.
pub fn zip_values<'a, K, V1, V2, S1, S2>(
    map1: &'a HashMap<K, V1, S1>,
    map2: &'a HashMap<K, V2, S2>,
) -> Vec<(&'a V1, &'a V2)>
where
    K: Eq + Hash,
    S2: BuildHasher,
{
    map1.iter()
        .filter_map(|(key, v1)| Some((v1, map2.get(key)?)))
        .collect()
}

pub fn intersects<'a, T, S>(set: &HashSet<T, S>, other: impl IntoIterator<Item = &'a T>) -> bool
where
    T: Eq + Hash + 'a,
    S: BuildHasher,
{
    other.into_iter().any(|item| set.contains(item))
}

pub trait CollectionsVecExt<T>: Sized {
    fn single_or_filter(self, predicate: impl FnMut(&T) -> bool) -> Self;
    fn single_or_let(self, function: impl FnOnce(Self) -> Self) -> Self;
    fn not_empty_or_let(self, function: impl FnOnce(Self) -> Self) -> Self;
}

impl<T> CollectionsVecExt<T> for Vec<T> {
    fn single_or_filter(mut self, mut predicate: impl FnMut(&T) -> bool) -> Self {
        if self.len() >= 2 {
            self.retain(|item| predicate(item));
        }
        self
    }

    fn single_or_let(self, function: impl FnOnce(Self) -> Self) -> Self {
        if self.len() < 2 { self } else { function(self) }
    }

    fn not_empty_or_let(self, function: impl FnOnce(Self) -> Self) -> Self {
        if !self.is_empty() {
            self
        } else {
            function(self)
        }
    }
}

pub trait CollectionsIteratorExt: Iterator + Sized {
    /// Appends `prefix`, the items rendered by `action` and separated by `separator`, and
    /// `postfix` to `buffer`.
    fn join_to_with_buffer(
        self,
        buffer: &mut String,
        separator: &str,
        prefix: &str,
        postfix: &str,
        mut action: impl FnMut(Self::Item, &mut String),
    ) {
        buffer.push_str(prefix);
        for (index, item) in self.enumerate() {
            if index > 0 {
                buffer.push_str(separator);
            }
            action(item, buffer);
        }
        buffer.push_str(postfix);
    }

    /// Pairs every item with the item before it.
    fn with_previous(self) -> WithPrevious<Self>
    where
        Self::Item: Clone,
    {
        WithPrevious {
            iter: self,
            previous: None,
        }
    }

    /// Pairs every item with the item after it.
    fn with_next(self) -> WithNext<Self>
    where
        Self::Item: Clone,
    {
        WithNext {
            iter: self.peekable(),
        }
    }
}

impl<I: Iterator> CollectionsIteratorExt for I {}

pub struct WithPrevious<I: Iterator> {
    iter: I,
    previous: Option<I::Item>,
}

impl<I: Iterator> Iterator for WithPrevious<I>
where
    I::Item: Clone,
{
    type Item = (I::Item, Option<I::Item>);

    fn next(&mut self) -> Option<Self::Item> {
        let next = self.iter.next()?;
        let previous = self.previous.replace(next.clone());
        Some((next, previous))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.iter.size_hint()
    }
}

pub struct WithNext<I: Iterator> {
    iter: Peekable<I>,
}

impl<I: Iterator> Iterator for WithNext<I>
where
    I::Item: Clone,
{
    type Item = (I::Item, Option<I::Item>);

    fn next(&mut self) -> Option<Self::Item> {
        let next = self.iter.next()?;
        Some((next, self.iter.peek().cloned()))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.iter.size_hint()
    }
}

/// A map from keys to lists of values that iterates in insertion order of the keys, the
/// equivalent of IntelliJ's `MultiMap`.
#[derive(Debug, Clone)]
pub struct MultiMap<K, V> {
    map: IndexMap<K, Vec<V>, FxBuildHasher>,
}

impl<K, V> Default for MultiMap<K, V> {
    fn default() -> Self {
        MultiMap {
            map: IndexMap::default(),
        }
    }
}

impl<K: Eq + Hash, V> MultiMap<K, V> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn put_value(&mut self, key: K, value: V) {
        self.map.entry(key).or_default().push(value);
    }

    pub fn put_values(&mut self, key: K, values: impl IntoIterator<Item = V>) {
        let mut values = values.into_iter().peekable();
        if values.peek().is_some() {
            self.map.entry(key).or_default().extend(values);
        }
    }

    /// The values of `key`, empty if there are none.
    pub fn get<Q>(&self, key: &Q) -> &[V]
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.map.get(key).map_or(&[], Vec::as_slice)
    }

    pub fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.map.contains_key(key)
    }

    pub fn remove<Q>(&mut self, key: &Q) -> Option<Vec<V>>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.map.shift_remove(key)
    }

    /// Removes one occurrence of `value` from the values of `key`, dropping the key once it has
    /// no values left.
    pub fn remove_value(&mut self, key: K, value: &V) -> bool
    where
        V: PartialEq,
    {
        let Entry::Occupied(mut entry) = self.map.entry(key) else {
            return false;
        };
        let Some(position) = entry.get().iter().position(|it| it == value) else {
            return false;
        };
        entry.get_mut().remove(position);
        if entry.get().is_empty() {
            entry.shift_remove();
        }
        true
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.map.keys()
    }

    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.map.values().flatten()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&K, &[V])> {
        self.map
            .iter()
            .map(|(key, values)| (key, values.as_slice()))
    }

    /// The number of keys.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn clear(&mut self) {
        self.map.clear();
    }
}

impl<K: Eq + Hash, V> FromIterator<(K, V)> for MultiMap<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        let mut map = MultiMap::new();
        map.extend(iter);
        map
    }
}

impl<K: Eq + Hash, V> Extend<(K, V)> for MultiMap<K, V> {
    fn extend<I: IntoIterator<Item = (K, V)>>(&mut self, iter: I) {
        for (key, value) in iter {
            self.put_value(key, value);
        }
    }
}

impl<K, V> IntoIterator for MultiMap<K, V> {
    type Item = (K, Vec<V>);
    type IntoIter = indexmap::map::IntoIter<K, Vec<V>>;

    fn into_iter(self) -> Self::IntoIter {
        self.map.into_iter()
    }
}

#[cfg(test)]
mod tests {
    use rustc_hash::FxHashSet;

    use super::*;

    #[test]
    fn list_helpers() {
        assert_eq!(vec![1].single_or_filter(|&it| it > 1), [1]);
        assert_eq!(vec![1, 2, 3].single_or_filter(|&it| it > 1), [2, 3]);
        assert_eq!(Vec::<i32>::new().not_empty_or_let(|_| vec![7]), [7]);
        assert_eq!(vec![1, 2].single_or_let(|list| list[1..].to_vec()), [2]);
        assert_eq!(map_capacity(2), 3);
        assert_eq!(map_capacity(12), 16);
        assert_eq!(make_bit_mask(3), 8);

        let set: FxHashSet<i32> = [1, 2].into_iter().collect();
        assert!(intersects(&set, &[5, 2]));
        assert!(!intersects(&set, &[5]));
    }

    #[test]
    fn iterator_helpers() {
        let mut buffer = String::from("fn");
        ["a", "b"]
            .iter()
            .join_to_with_buffer(&mut buffer, ", ", "(", ")", |item, buffer| {
                buffer.push_str(item)
            });
        assert_eq!(buffer, "fn(a, b)");

        let previous: Vec<_> = [1, 2, 3].into_iter().with_previous().collect();
        assert_eq!(previous, [(1, None), (2, Some(1)), (3, Some(2))]);
        let next: Vec<_> = [1, 2, 3].into_iter().with_next().collect();
        assert_eq!(next, [(1, Some(2)), (2, Some(3)), (3, None)]);
    }

    #[test]
    fn multi_map() {
        let mut map: MultiMap<&str, i32> = [("b", 1), ("a", 2), ("b", 3)].into_iter().collect();
        assert_eq!(map.keys().copied().collect::<Vec<_>>(), ["b", "a"]);
        assert_eq!(map.get("b"), [1, 3]);
        assert_eq!(map.get("c"), [] as [i32; 0]);
        assert_eq!(map.values().copied().collect::<Vec<_>>(), [1, 3, 2]);

        assert!(map.remove_value("a", &2));
        assert!(!map.contains_key("a"));
        assert!(!map.remove_value("b", &7));
        map.put_values("c", []);
        assert!(!map.contains_key("c"));
        assert_eq!(map.remove("b"), Some(vec![1, 3]));
        assert!(map.is_empty());
    }
}
