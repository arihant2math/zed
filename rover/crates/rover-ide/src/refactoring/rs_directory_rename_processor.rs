//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/RsDirectoryRenameProcessor.kt

use rover_base::constants::MOD_RS_FILE;
use rover_base::openapiext::Testmark;
use rover_base::vfs::VfsPath;
use rover_core::psi::element::AnyRsElement;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;

use super::rs_rename_processor::{AllRenames, RenameTarget};

/// Renames directories of Cargo projects together with the module file they belong to:
/// `mod.rs` inside the directory or `<directory>.rs` next to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RsDirectoryRenameProcessor {
    /// Whether to rename the module file and search for references along with a directory,
    /// IntelliJ's `RefactoringSettings.RENAME_SEARCH_FOR_REFERENCES_FOR_DIRECTORY`.
    pub search_for_references_for_directory: bool,
}

impl Default for RsDirectoryRenameProcessor {
    fn default() -> RsDirectoryRenameProcessor {
        RsDirectoryRenameProcessor {
            search_for_references_for_directory: true,
        }
    }
}

impl RsDirectoryRenameProcessor {
    /// Whether `element` is a directory inside a Cargo project; directories outside of
    /// Cargo projects are left to other processors.
    pub fn can_process_element(&self, db: &RoverDb, element: &RenameTarget) -> bool {
        let RenameTarget::Directory(directory) = element else {
            return false;
        };
        db.cargo_projects()
            .is_some_and(|it| it.find_project_for_file(directory).is_some())
    }

    /// Adds the module file of the directory `element` to `all_renames`.
    pub fn prepare_renaming(
        &self,
        db: &RoverDb,
        element: &RenameTarget,
        new_name: &str,
        all_renames: &mut AllRenames,
    ) {
        RsDirectoryRenameProcessorTestmarks::RUST_DIR_RENAME_HANDLER.hit();
        let RenameTarget::Directory(directory) = element else {
            return;
        };
        if !self.search_for_references_for_directory {
            return;
        }
        let Some(mod_file) = find_module_file(db, directory) else {
            return;
        };
        all_renames.insert(RenameTarget::Element(mod_file), new_name.to_owned());
    }
}

/// The module file of `directory`: `mod.rs` inside of it or `<directory>.rs` next to it.
fn find_module_file(db: &RoverDb, directory: &VfsPath) -> Option<AnyRsElement> {
    let vfs = db.vfs();
    let candidate = directory.join(MOD_RS_FILE);
    let file = vfs.find_file(&candidate).or_else(|| {
        let sibling = directory
            .parent()?
            .join(&format!("{}.rs", directory.name()));
        vfs.find_file(&sibling)
    })?;
    RsFile::from_file_id(db, file.file_id()).map(AnyRsElement::from)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RsDirectoryRenameProcessorTestmarks;

impl RsDirectoryRenameProcessorTestmarks {
    pub const RUST_DIR_RENAME_HANDLER: Testmark = Testmark::new("RustDirRenameHandler");
}
