//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/util/IndexKeyMap.kt

use std::marker::PhantomData;

use crate::mir::with_index::WithIndex;

#[derive(Debug, Clone)]
pub struct IndexKeyMap<K: WithIndex, V> {
    inner: Vec<Option<V>>,
    _marker: PhantomData<fn(&K)>,
}

impl<K: WithIndex, V> IndexKeyMap<K, V> {
    pub fn new() -> Self {
        Self {
            inner: Vec::new(),
            _marker: PhantomData,
        }
    }

    pub fn from_list_unchecked(list: Vec<V>) -> Self {
        Self {
            inner: list.into_iter().map(Some).collect(),
            _marker: PhantomData,
        }
    }

    pub fn len(&self) -> usize {
        self.inner.iter().filter(|it| it.is_some()).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn clear(&mut self) {
        self.inner.iter_mut().for_each(|it| *it = None);
    }

    pub fn remove(&mut self, key: &K) -> Option<V> {
        self.inner.get_mut(key.index()).and_then(Option::take)
    }

    pub fn put_all(&mut self, from: impl IntoIterator<Item = (K, V)>) {
        for (k, v) in from {
            self.put(&k, v);
        }
    }

    pub fn put(&mut self, key: &K, value: V) -> Option<V> {
        let index = key.index();
        if self.inner.len() <= index {
            self.inner.resize_with(index + 1, || None);
        }
        self.inner[index].replace(value)
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        self.inner.get(key.index()).and_then(Option::as_ref)
    }

    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.inner.get_mut(key.index()).and_then(Option::as_mut)
    }

    pub fn get_or_put_with(&mut self, key: &K, default: impl FnOnce() -> V) -> &mut V {
        let index = key.index();
        if self.inner.len() <= index {
            self.inner.resize_with(index + 1, || None);
        }
        self.inner[index].get_or_insert_with(default)
    }

    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.inner.iter().flatten()
    }

    pub fn contains_value(&self, value: &V) -> bool
    where
        V: PartialEq,
    {
        self.values().any(|it| it == value)
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.get(key).is_some()
    }
}

impl<K: WithIndex, V> Default for IndexKeyMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}
