//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/RsMoveFilesOrDirectoriesHandler.kt

use rover_base::constants::RsLanguage;
use rover_base::vfs::VfsPath;
use rover_core::psi::element::AnyRsMod;
use rover_core::psi::ext::{RsElementExt, RsElementPsiElementExt, RsMod, RsQualifiedNamedElement};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;

use crate::framework::refactoring::RefactoringContext;
use crate::refactoring::move_::rs_move_files_or_directories_processor::MoveCallback;

/// An element the file move refactoring works on: a file or a directory.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FileOrDirectory {
    File(VfsPath),
    Directory(VfsPath),
}

impl FileOrDirectory {
    pub fn path(&self) -> &VfsPath {
        match self {
            FileOrDirectory::File(path) | FileOrDirectory::Directory(path) => path,
        }
    }

    /// The file to move for this element: the file itself, the module file of a directory.
    /// `None` for directories that are not the owned directory of a module and for files that
    /// are not Rust files.
    pub fn adjust_for_move(&self, db: &RoverDb) -> Option<RsFile> {
        todo!()
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RsMoveFilesOrDirectoriesHandler;

impl RsMoveFilesOrDirectoriesHandler {
    pub fn supports_language(&self, language: &str) -> bool {
        language == RsLanguage::ID
    }

    pub fn adjust_target_for_move(
        &self,
        target_container: Option<FileOrDirectory>,
    ) -> Option<FileOrDirectory> {
        if let Some(FileOrDirectory::File(path)) = &target_container
            && let Some(directory) = path.parent()
        {
            return Some(FileOrDirectory::Directory(directory));
        }
        target_container
    }

    pub fn adjust_for_move(
        &self,
        db: &RoverDb,
        elements: &[FileOrDirectory],
        target_element: Option<&FileOrDirectory>,
    ) -> Option<Vec<FileOrDirectory>> {
        todo!()
    }

    pub fn can_move(
        &self,
        db: &RoverDb,
        elements: &[FileOrDirectory],
        target_container: Option<FileOrDirectory>,
    ) -> bool {
        todo!()
    }

    pub fn do_move(
        &self,
        ctx: &mut RefactoringContext<'_>,
        elements: &[FileOrDirectory],
        target_container: Option<FileOrDirectory>,
        move_callback: Option<Box<dyn MoveCallback>>,
    ) {
        todo!()
    }

    pub fn try_to_move(&self, ctx: &mut RefactoringContext<'_>, element: FileOrDirectory) -> bool {
        if !self.can_move(ctx.db, std::slice::from_ref(&element), None) {
            return false;
        }
        self.do_move(ctx, &[element], None, None);
        true
    }
}

/// The module file of the directory in its default location: `<directory>/mod.rs` or
/// `<parent of directory>/<directory name>.rs`, unless both exist.
pub fn get_owning_mod_at_default_location(db: &RoverDb, directory: &VfsPath) -> Option<RsFile> {
    todo!()
}

fn can_be_moved(db: &RoverDb, file: &RsFile) -> bool {
    let module = AnyRsMod::from(file.clone());
    module.mod_name(db).is_some()
        && module.crate_root(db).is_some()
        && module.crate_relative_path(db).is_some()
        && !module.is_crate_root(db)
        && file.is_at_least_edition_2018(db)
        && module.path_attribute(db).is_none()
}
