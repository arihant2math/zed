//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/RsPromoteModuleToDirectoryAction.kt

use rover_base::vfs::VfsPath;
use rover_cargo::project::workspace::TargetKind;
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_db::RoverDb;
use rover_db::edit::PsiTransaction;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::framework::refactoring::{RefactoringContext, RefactoringHandler};

/// Turns the module file `foo.rs` into the directory module `foo/mod.rs` (`foo/main.rs` for
/// crate roots).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsPromoteModuleToDirectoryAction;

impl RsPromoteModuleToDirectoryAction {
    pub fn is_enabled_on_elements(&self, db: &RoverDb, elements: &[VfsPath]) -> bool {
        elements.iter().all(|it| is_promotable(db, it))
    }

    pub fn is_available_in_editor_only(&self) -> bool {
        false
    }

    /// Promotes the Rust files among `elements`.
    pub fn invoke_on_elements(&self, ctx: &mut ActionContext<'_>, elements: &[VfsPath]) {
        todo!()
    }

    /// Moves `file` into a new directory named after it and renames it to `mod.rs` (`main.rs`
    /// for crate roots). Returns the new path of the file, `None` if it has no parent
    /// directory.
    pub fn expand_module(
        db: &RoverDb,
        transaction: &mut PsiTransaction,
        file: &RsFile,
    ) -> Option<VfsPath> {
        todo!()
    }
}

impl RefactoringHandler for RsPromoteModuleToDirectoryAction {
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

/// Whether `element` is a Rust file that is not yet a directory module: a non-`mod.rs` module
/// file, or a crate root other than `main.rs` of a binary, test, example or bench target.
fn is_promotable(db: &RoverDb, element: &VfsPath) -> bool {
    todo!()
}

fn is_promotable_target_kind(kind: &TargetKind) -> bool {
    matches!(
        kind,
        TargetKind::Bin | TargetKind::Test | TargetKind::ExampleBin | TargetKind::Bench
    )
}
