//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/util/SmartListMap.kt

use std::hash::Hash;

use super::t_hash_map_base::{THashMapBase, THashMapValues};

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
        todo!()
    }

    fn create_new_arrays(&mut self, capacity: usize) {
        self.items = std::iter::repeat_with(|| None).take(capacity).collect();
    }

    fn rehash(&mut self, new_capacity: usize, moves: &[(usize, usize)]) {
        todo!()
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
        todo!()
    }
}
