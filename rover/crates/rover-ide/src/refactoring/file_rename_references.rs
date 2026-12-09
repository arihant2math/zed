use rover_base::ids::FileId;
use rover_base::vfs::VfsPath;
use rover_db::RoverDb;
use rover_syntax::text_edit::TextEdit;

/// Updates the references to a file or a directory in files the Rust rename refactoring knows
/// nothing about, like the paths in `Cargo.toml`.
pub trait FileRenameReferenceUpdater: Sync {
    /// The edits of the current texts of files that keep their references to `from` valid when
    /// it is renamed to `to`.
    fn edits_for_rename(
        &self,
        db: &RoverDb,
        from: &VfsPath,
        to: &VfsPath,
    ) -> Vec<(FileId, TextEdit)>;
}

/// The registration of a [`FileRenameReferenceUpdater`], made with `inventory::submit!`.
pub struct FileRenameReferenceUpdaterRegistration(pub &'static dyn FileRenameReferenceUpdater);

inventory::collect!(FileRenameReferenceUpdaterRegistration);

/// The edits of all registered updaters for the renaming of `from` to `to`.
pub fn file_rename_reference_edits(
    db: &RoverDb,
    from: &VfsPath,
    to: &VfsPath,
) -> Vec<(FileId, TextEdit)> {
    inventory::iter::<FileRenameReferenceUpdaterRegistration>()
        .flat_map(|registration| registration.0.edits_for_rename(db, from, to))
        .collect()
}
