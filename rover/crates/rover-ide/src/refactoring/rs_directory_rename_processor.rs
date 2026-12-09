//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/RsDirectoryRenameProcessor.kt

use rover_base::openapiext::Testmark;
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
        todo!()
    }

    /// Adds the module file of the directory `element` to `all_renames`.
    pub fn prepare_renaming(
        &self,
        db: &RoverDb,
        element: &RenameTarget,
        new_name: &str,
        all_renames: &mut AllRenames,
    ) {
        todo!()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RsDirectoryRenameProcessorTestmarks;

impl RsDirectoryRenameProcessorTestmarks {
    pub const RUST_DIR_RENAME_HANDLER: Testmark = Testmark::new("RustDirRenameHandler");
}
