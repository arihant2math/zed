//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/RsDowngradeModuleToFile.kt

use rover_base::vfs::VfsPath;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_db::edit::PsiTransaction;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::framework::refactoring::{RefactoringContext, RefactoringHandler};

/// Turns the directory module `foo/mod.rs`, whose directory holds nothing else, into the
/// module file `foo.rs`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsDowngradeModuleToFile;

impl RsDowngradeModuleToFile {
    /// Whether all `elements` (files or directories) are directory modules.
    pub fn is_enabled_on_elements(&self, db: &RoverDb, elements: &[VfsPath]) -> bool {
        elements.iter().all(|it| is_directory_mod(db, it))
    }

    pub fn is_available_in_editor_only(&self) -> bool {
        false
    }

    /// Downgrades the directory modules `elements`, given as their `mod.rs` files or their
    /// directories.
    pub fn invoke_on_elements(&self, ctx: &mut ActionContext<'_>, elements: &[VfsPath]) {
        todo!()
    }
}

impl RefactoringHandler for RsDowngradeModuleToFile {
    fn is_available_on_element_in_editor_and_file(
        &self,
        db: &RoverDb,
        _element: &SyntaxToken,
        _editor: &Editor,
        file: &RsFileBase,
    ) -> bool {
        todo!()
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        todo!()
    }
}

/// Moves the `mod.rs` file of `file_or_directory` next to its directory as `<directory>.rs`
/// and deletes the directory.
fn contract_module(db: &RoverDb, transaction: &mut PsiTransaction, file_or_directory: &VfsPath) {
    todo!()
}

/// Whether `element` is a `mod.rs` file alone in its directory, or a directory holding only a
/// `mod.rs` file.
fn is_directory_mod(db: &RoverDb, element: &VfsPath) -> bool {
    todo!()
}
