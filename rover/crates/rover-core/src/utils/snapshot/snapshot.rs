//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/utils/snapshot/Snapshot.kt

use std::cell::RefCell;
use std::rc::Rc;

pub trait Snapshot {
    fn commit(&mut self);
    fn rollback(&mut self);
}

pub trait Undoable {
    fn undo(&mut self);
}

/// An entity that allows you to take a snapshot ([`Snapshotable::start_snapshot`]) and then roll back to snapshot state.
pub trait Snapshotable {
    fn undo_log(&self) -> &UndoLog;

    fn start_snapshot(&self) -> Box<dyn Snapshot> {
        self.undo_log().start_snapshot()
    }
}

#[derive(Default)]
pub struct UndoLog {
    undo_log: Rc<RefCell<Vec<LogEntry>>>,
}

enum LogEntry {
    OpenSnapshot,
    CommittedSnapshot,
    Change(Box<dyn Undoable>),
}

impl UndoLog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn log_change(&self, undoable: impl Undoable + 'static) {
        if self.in_snapshot() {
            self.undo_log
                .borrow_mut()
                .push(LogEntry::Change(Box::new(undoable)));
        }
    }

    pub fn start_snapshot(&self) -> Box<dyn Snapshot> {
        LogBasedSnapshot::start(Rc::clone(&self.undo_log))
    }

    fn in_snapshot(&self) -> bool {
        !self.undo_log.borrow().is_empty()
    }
}

struct LogBasedSnapshot {
    undo_log: Rc<RefCell<Vec<LogEntry>>>,
    position: usize,
}

impl LogBasedSnapshot {
    fn start(undo_log: Rc<RefCell<Vec<LogEntry>>>) -> Box<dyn Snapshot> {
        let position = {
            let mut log = undo_log.borrow_mut();
            log.push(LogEntry::OpenSnapshot);
            log.len() - 1
        };
        Box::new(Self { undo_log, position })
    }

    fn assert_open_snapshot(&self) {
        todo!()
    }
}

impl Snapshot for LogBasedSnapshot {
    fn commit(&mut self) {
        todo!()
    }

    fn rollback(&mut self) {
        todo!()
    }
}

pub struct CombinedSnapshot {
    snapshots: Vec<Box<dyn Snapshot>>,
}

impl CombinedSnapshot {
    pub fn new(snapshots: Vec<Box<dyn Snapshot>>) -> Self {
        Self { snapshots }
    }
}

impl Snapshot for CombinedSnapshot {
    fn rollback(&mut self) {
        for snapshot in &mut self.snapshots {
            snapshot.rollback();
        }
    }

    fn commit(&mut self) {
        for snapshot in &mut self.snapshots {
            snapshot.commit();
        }
    }
}
