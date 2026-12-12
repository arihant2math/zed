//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/utils/snapshot/SnapshotSet.kt

use std::cell::{Ref, RefCell};
use std::hash::Hash;
use std::rc::Rc;

use rustc_hash::FxHashSet;

use super::snapshot::{Snapshotable, UndoLog, Undoable};

pub struct SnapshotSet<E> {
    undo_log: UndoLog,
    inner: Rc<RefCell<FxHashSet<E>>>,
}

impl<E> Default for SnapshotSet<E> {
    fn default() -> Self {
        Self {
            undo_log: UndoLog::new(),
            inner: Rc::default(),
        }
    }
}

impl<E> Snapshotable for SnapshotSet<E> {
    fn undo_log(&self) -> &UndoLog {
        &self.undo_log
    }
}

impl<E: Eq + Hash + Clone + 'static> SnapshotSet<E> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&self, element: E) -> bool {
        let success = self.inner.borrow_mut().insert(element.clone());
        if success {
            self.undo_log.log_change(Insert {
                inner: Rc::clone(&self.inner),
                element,
            });
        }
        success
    }
}

impl<E: Eq + Hash> SnapshotSet<E> {
    pub fn len(&self) -> usize {
        self.inner.borrow().len()
    }

    pub fn is_empty(&self) -> bool {
        self.inner.borrow().is_empty()
    }

    pub fn borrow(&self) -> Ref<'_, FxHashSet<E>> {
        self.inner.borrow()
    }

    pub fn contains(&self, element: &E) -> bool {
        self.inner.borrow().contains(element)
    }

    pub fn contains_all<'a>(&self, elements: impl IntoIterator<Item = &'a E>) -> bool
    where
        E: 'a,
    {
        let inner = self.inner.borrow();
        elements.into_iter().all(|e| inner.contains(e))
    }

    pub fn iter(&self) -> std::vec::IntoIter<E>
    where
        E: Clone,
    {
        self.inner
            .borrow()
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
    }
}

struct Insert<E> {
    inner: Rc<RefCell<FxHashSet<E>>>,
    element: E,
}

impl<E: Eq + Hash> Undoable for Insert<E> {
    fn undo(&mut self) {
        self.inner.borrow_mut().remove(&self.element);
    }
}
