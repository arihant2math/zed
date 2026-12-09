//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/util/SmartListMap.kt

use std::hash::Hash;

use super::t_hash_map_base::{InsertionIndex, THashMapBase, THashMapValues};

/// An optimized `HashMap<K, Vec<V>>` which stores single values without a list.
pub type SmartListMap<K, V> = THashMapBase<K, SmartListValues<V>>;

/// A list of values stored in a slot of a [`SmartListMap`].
#[derive(Debug, Clone, PartialEq, Eq)]
enum SmartListItem<V> {
    Single(V),
    List(Vec<V>),
}

impl<V> SmartListItem<V> {
    fn as_slice(&self) -> &[V] {
        match self {
            SmartListItem::Single(value) => std::slice::from_ref(value),
            SmartListItem::List(values) => values,
        }
    }

    fn into_vec(self) -> Vec<V> {
        match self {
            SmartListItem::Single(value) => vec![value],
            SmartListItem::List(values) => values,
        }
    }
}

/// The value storage of a [`SmartListMap`].
#[derive(Debug, Clone)]
pub struct SmartListValues<V> {
    items: Box<[Option<SmartListItem<V>>]>,
}

impl<V> Default for SmartListValues<V> {
    fn default() -> Self {
        SmartListValues {
            items: Box::default(),
        }
    }
}

impl<V> THashMapValues for SmartListValues<V> {
    type Value = Vec<V>;
    type ValueRef<'a>
        = &'a [V]
    where
        Self: 'a;

    fn get_value_at_index(&self, index: usize) -> Option<&[V]> {
        self.items[index].as_ref().map(SmartListItem::as_slice)
    }

    fn set_value_at_index(&mut self, index: usize, value: Vec<V>) -> Option<Vec<V>> {
        let item = match <[V; 1]>::try_from(value) {
            Ok([single]) => SmartListItem::Single(single),
            Err(list) => SmartListItem::List(list),
        };
        self.items[index].replace(item).map(SmartListItem::into_vec)
    }

    fn create_new_arrays(&mut self, capacity: usize) {
        self.items = std::iter::repeat_with(|| None).take(capacity).collect();
    }

    fn rehash(&mut self, new_capacity: usize, moves: &[(usize, usize)]) {
        let mut old_items = std::mem::take(&mut self.items);
        self.create_new_arrays(new_capacity);
        for &(new_index, old_index) in moves {
            self.items[new_index] = old_items[old_index].take();
        }
    }
}

impl<K, V> THashMapBase<K, SmartListValues<V>> {
    pub fn new() -> Self {
        THashMapBase::with_values(SmartListValues::default())
    }
}

impl<K, V> Default for THashMapBase<K, SmartListValues<V>> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Hash + Eq, V> THashMapBase<K, SmartListValues<V>> {
    /// Appends `value` to the list of values of `key`.
    pub fn add_value(&mut self, key: K, value: V) {
        match self.insertion_index(&key) {
            InsertionIndex::Occupied(index) => {
                let items = &mut self.values_storage_mut().items;
                let existing = items[index]
                    .take()
                    .expect("invariant: every occupied slot has a value");
                items[index] = Some(match existing {
                    SmartListItem::Single(first) => SmartListItem::List(vec![first, value]),
                    SmartListItem::List(mut values) => {
                        values.push(value);
                        SmartListItem::List(values)
                    }
                });
            }
            InsertionIndex::Free(index) => {
                self.set_key_at_index(index, key);
                self.values_storage_mut().items[index] = Some(SmartListItem::Single(value));
                self.post_insert_hook();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_value_keeps_order_across_rehash() {
        let mut map = SmartListMap::<u32, u32>::new();
        for key in 0..100 {
            map.add_value(key, key);
        }
        for key in 0..100 {
            if key % 3 == 0 {
                map.add_value(key, key + 1000);
            }
        }
        assert_eq!(map.size(), 100);
        assert_eq!(map.get(&1), Some(&[1][..]));
        assert_eq!(map.get(&99), Some(&[99, 1099][..]));
        assert_eq!(map.get(&100), None);
    }
}
