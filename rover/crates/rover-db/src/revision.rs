use dashmap::DashMap;
use rover_base::ids::FileId;
use rover_base::mod_tracker::{AtomicModificationCounter, Revision};
use rustc_hash::FxBuildHasher;

/// The revisions at which the contents and the Rust structure of a file last changed, both
/// expressed as values of [`DbRevisions::global_rev`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct FileRevisions {
    pub content: Revision,
    pub structure: Revision,
}

/// The modification trackers of a [`crate::RoverDb`]. All counters are monotonic and only bumped
/// inside write transactions.
#[derive(Debug, Default)]
pub struct DbRevisions {
    global: AtomicModificationCounter,
    rust_structure: AtomicModificationCounter,
    deps_structure: AtomicModificationCounter,
    psi: AtomicModificationCounter,
    cargo: AtomicModificationCounter,
    files: DashMap<FileId, FileRevisions, FxBuildHasher>,
}

impl DbRevisions {
    pub fn new() -> DbRevisions {
        DbRevisions::default()
    }

    /// Bumped by every write transaction.
    pub fn global_rev(&self) -> Revision {
        Revision(self.global.get())
    }

    /// Bumped by every change that may affect name resolution or type inference, i.e. every
    /// Rust change except edits strictly inside function bodies. The equivalent of
    /// `RsPsiManager.rustStructureModificationTracker`.
    pub fn rust_structure_rev(&self) -> Revision {
        Revision(self.rust_structure.get())
    }

    /// Like [`DbRevisions::rust_structure_rev`], but not bumped by changes of workspace files.
    /// The equivalent of `RsPsiManager.rustStructureModificationTrackerInDependencies`.
    pub fn deps_structure_rev(&self) -> Revision {
        Revision(self.deps_structure.get())
    }

    /// Bumped by every change of any file contents. The equivalent of
    /// `PsiModificationTracker.MODIFICATION_COUNT`.
    pub fn psi_rev(&self) -> Revision {
        Revision(self.psi.get())
    }

    /// Bumped by changes of the Cargo project model (projects, workspaces, cfg options,
    /// features).
    pub fn cargo_rev(&self) -> Revision {
        Revision(self.cargo.get())
    }

    pub fn global_tracker(&self) -> &AtomicModificationCounter {
        &self.global
    }

    pub fn rust_structure_tracker(&self) -> &AtomicModificationCounter {
        &self.rust_structure
    }

    pub fn deps_structure_tracker(&self) -> &AtomicModificationCounter {
        &self.deps_structure
    }

    pub fn psi_tracker(&self) -> &AtomicModificationCounter {
        &self.psi
    }

    pub fn cargo_tracker(&self) -> &AtomicModificationCounter {
        &self.cargo
    }

    pub fn file_revisions(&self, file_id: FileId) -> FileRevisions {
        self.files.get(&file_id).map(|it| *it).unwrap_or_default()
    }

    pub fn file_content_rev(&self, file_id: FileId) -> Revision {
        self.file_revisions(file_id).content
    }

    pub fn file_structure_rev(&self, file_id: FileId) -> Revision {
        self.file_revisions(file_id).structure
    }

    pub(crate) fn bump_global(&self) -> Revision {
        Revision(self.global.increment())
    }

    pub(crate) fn bump_psi(&self) {
        self.psi.increment();
    }

    pub(crate) fn bump_cargo(&self) {
        self.cargo.increment();
    }

    /// Records a structure change, also counting it as a dependency change unless it happened
    /// in a workspace file.
    pub(crate) fn bump_rust_structure(&self, is_workspace_change: bool) {
        self.rust_structure.increment();
        if !is_workspace_change {
            self.deps_structure.increment();
        }
    }

    pub(crate) fn record_file_change(&self, file_id: FileId, revision: Revision, structural: bool) {
        let mut entry = self.files.entry(file_id).or_default();
        entry.content = revision;
        if structural {
            entry.structure = revision;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structure_changes_of_dependencies_bump_both_trackers() {
        let revisions = DbRevisions::new();
        revisions.bump_rust_structure(true);
        assert_eq!(revisions.rust_structure_rev(), Revision(1));
        assert_eq!(revisions.deps_structure_rev(), Revision(0));
        revisions.bump_rust_structure(false);
        assert_eq!(revisions.rust_structure_rev(), Revision(2));
        assert_eq!(revisions.deps_structure_rev(), Revision(1));
    }

    #[test]
    fn file_revisions() {
        let revisions = DbRevisions::new();
        let file = FileId(3);
        assert_eq!(revisions.file_revisions(file), FileRevisions::default());
        let rev = revisions.bump_global();
        revisions.record_file_change(file, rev, true);
        let rev2 = revisions.bump_global();
        revisions.record_file_change(file, rev2, false);
        assert_eq!(
            revisions.file_revisions(file),
            FileRevisions {
                content: rev2,
                structure: rev
            }
        );
    }
}
