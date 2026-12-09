//! Running editing actions whose result is sent to the client as an edit instead of being
//! applied by the server.
//!
//! The IDE actions of the engine edit the database as they go: they commit intermediate
//! states to re-parse and re-resolve. The server only learns the edit an action made once it
//! finished, sends that edit to the client, and restores the files the action changed, so the
//! database keeps mirroring the documents of the client.

use std::sync::Arc;

use parking_lot::Mutex;
use rover_base::ids::FileId;
use rover_base::vfs::VfsPath;
use rover_db::events::{FilesChanged, SubscriptionId};
use rover_db::{Change, RoverDb};
use rustc_hash::{FxHashMap, FxHashSet};

/// The database together with the texts of the documents open in the client.
pub struct Sandbox {
    db: Arc<RoverDb>,
    documents: FxHashMap<VfsPath, Arc<str>>,
}

impl Sandbox {
    pub fn new(db: Arc<RoverDb>, documents: FxHashMap<VfsPath, Arc<str>>) -> Sandbox {
        Sandbox { db, documents }
    }

    pub fn db(&self) -> &Arc<RoverDb> {
        &self.db
    }

    /// Runs `action`, which may change files of the database, then restores every changed
    /// file: open documents to the text of the client, other files to their contents on disk.
    pub fn run<R>(&self, action: impl FnOnce(&RoverDb) -> R) -> R {
        let changed: Arc<Mutex<FxHashSet<FileId>>> = Arc::default();
        let subscription = self.db.events().subscribe::<FilesChanged>({
            let changed = changed.clone();
            move |event| {
                let mut changed = changed.lock();
                changed.extend(event.changed.iter().copied());
                changed.extend(event.deleted.iter().copied());
            }
        });
        let _restore = RestoreGuard {
            sandbox: self,
            changed,
            subscription,
        };
        action(&self.db)
    }

    fn restore(&self, changed: &FxHashSet<FileId>) {
        let mut change = Change::new();
        for &file_id in changed {
            let Some(path) = self.db.vfs().path(file_id) else {
                continue;
            };
            match self.documents.get(&path) {
                Some(text) => {
                    change.set_file_text(path, text.clone());
                }
                None if path.is_local() => {
                    change.remove_overlay(path);
                }
                None => {}
            }
        }
        if !change.is_empty()
            && let Err(error) = self.db.apply_change(change)
        {
            tracing::error!("failed to restore the files changed by an action: {error}");
        }
    }
}

/// Restores the changed files when the action finishes, also when it unwinds.
struct RestoreGuard<'a> {
    sandbox: &'a Sandbox,
    changed: Arc<Mutex<FxHashSet<FileId>>>,
    subscription: SubscriptionId,
}

impl Drop for RestoreGuard<'_> {
    fn drop(&mut self) {
        self.sandbox.db.events().unsubscribe(self.subscription);
        let changed = std::mem::take(&mut *self.changed.lock());
        self.sandbox.restore(&changed);
    }
}
