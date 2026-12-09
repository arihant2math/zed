//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/utils/snapshot/SnapshotList.kt

use std::cell::{Ref, RefCell};
use std::rc::Rc;

use super::snapshot::{Snapshotable, Undoable, UndoLog};

pub struct SnapshotList<E> {
    undo_log: UndoLog,
    inner: Rc<RefCell<Vec<E>>>,
}

impl<E> Default for SnapshotList<E> {
    fn default() -> Self {
        Self {
            undo_log: UndoLog::new(),
            inner: Rc::default(),
        }
    }
}

impl<E> Snapshotable for SnapshotList<E> {
    fn undo_log(&self) -> &UndoLog {
        &self.undo_log
    }
}

impl<E: 'static> SnapshotList<E> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&self, element: E) -> bool {
        self.inner.borrow_mut().push(element);
        self.undo_log.log_change(Insert {
            inner: Rc::clone(&self.inner),
        });
        true
    }
}

impl<E> SnapshotList<E> {
    pub fn len(&self) -> usize {
        self.inner.borrow().len()
    }

    pub fn is_empty(&self) -> bool {
        self.inner.borrow().is_empty()
    }

    pub fn borrow(&self) -> Ref<'_, Vec<E>> {
        self.inner.borrow()
    }

    pub fn contains(&self, element: &E) -> bool
    where
        E: PartialEq,
    {
        self.inner.borrow().contains(element)
    }

    pub fn contains_all<'a>(&self, elements: impl IntoIterator<Item = &'a E>) -> bool
    where
        E: PartialEq + 'a,
    {
        let inner = self.inner.borrow();
        elements.into_iter().all(|e| inner.contains(e))
    }

    pub fn iter(&self) -> std::vec::IntoIter<E>
    where
        E: Clone,
    {
        self.inner.borrow().clone().into_iter()
    }
}

struct Insert<E> {
    inner: Rc<RefCell<Vec<E>>>,
}

impl<E> Undoable for Insert<E> {
    fn undo(&mut self) {
        self.inner.borrow_mut().pop();
    }
}
