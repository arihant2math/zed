//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/utils/snapshot/SnapshotMap.kt

use std::cell::{Ref, RefCell};
use std::hash::Hash;
use std::rc::Rc;

use rustc_hash::FxHashMap;

use super::snapshot::{Snapshotable, Undoable, UndoLog};

pub struct SnapshotMap<K, V> {
    undo_log: UndoLog,
    inner: Rc<RefCell<FxHashMap<K, V>>>,
}

impl<K, V> Default for SnapshotMap<K, V> {
    fn default() -> Self {
        Self {
            undo_log: UndoLog::new(),
            inner: Rc::default(),
        }
    }
}

impl<K, V> Snapshotable for SnapshotMap<K, V> {
    fn undo_log(&self) -> &UndoLog {
        &self.undo_log
    }
}

impl<K: Eq + Hash + Clone + 'static, V: Clone + 'static> SnapshotMap<K, V> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&self, key: K, value: V) {
        self.put(key, value);
    }

    pub fn put(&self, key: K, value: V) -> Option<V> {
        let old_value = self.inner.borrow_mut().insert(key.clone(), value);
        let inner = Rc::clone(&self.inner);
        match &old_value {
            None => self.undo_log.log_change(Insert { inner, key }),
            Some(old) => self.undo_log.log_change(Overwrite {
                inner,
                key,
                old_value: Some(old.clone()),
            }),
        }
        old_value
    }
}

impl<K: Eq + Hash, V> SnapshotMap<K, V> {
    pub fn len(&self) -> usize {
        self.inner.borrow().len()
    }

    pub fn is_empty(&self) -> bool {
        self.inner.borrow().is_empty()
    }

    pub fn borrow(&self) -> Ref<'_, FxHashMap<K, V>> {
        self.inner.borrow()
    }

    pub fn iter(&self) -> std::vec::IntoIter<(K, V)>
    where
        K: Clone,
        V: Clone,
    {
        self.inner
            .borrow()
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<Vec<_>>()
            .into_iter()
    }

    pub fn contains(&self, key: &K) -> bool {
        self.inner.borrow().contains_key(key)
    }

    pub fn get(&self, key: &K) -> Option<V>
    where
        V: Clone,
    {
        self.inner.borrow().get(key).cloned()
    }
}

struct Insert<K, V> {
    inner: Rc<RefCell<FxHashMap<K, V>>>,
    key: K,
}

impl<K: Eq + Hash, V> Undoable for Insert<K, V> {
    fn undo(&mut self) {
        self.inner.borrow_mut().remove(&self.key);
    }
}

struct Overwrite<K, V> {
    inner: Rc<RefCell<FxHashMap<K, V>>>,
    key: K,
    old_value: Option<V>,
}

impl<K: Eq + Hash + Clone, V> Undoable for Overwrite<K, V> {
    fn undo(&mut self) {
        if let Some(old_value) = self.old_value.take() {
            self.inner.borrow_mut().insert(self.key.clone(), old_value);
        }
    }
}
