//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/RsPromoteModuleToDirectoryAction.kt

use rover_base::constants::{MAIN_RS_FILE, MOD_RS_FILE};
use rover_base::vfs::VfsPath;
use rover_cargo::project::workspace::TargetKind;
use rover_core::crate_::CrateExt;
use rover_core::psi::ext::{RsElementExt, RsMod};
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_db::RoverDb;
use rover_db::edit::{FileSystemEdit, PsiTransaction};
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
        promote_files(ctx.db, &mut ctx.transaction, elements);
    }

    /// Moves `file` into a new directory named after it and renames it to `mod.rs` (`main.rs`
    /// for crate roots). Returns the new path of the file, `None` if it has no parent
    /// directory.
    pub fn expand_module(
        db: &RoverDb,
        transaction: &mut PsiTransaction,
        file: &RsFile,
    ) -> Option<VfsPath> {
        let path = file.path(db)?;
        let Some(directory) = path.parent() else {
            tracing::error!("can't expand file: no parent directory for {}", path.url());
            return None;
        };
        let name = if file.psi_node().is_crate_root(db) {
            MAIN_RS_FILE
        } else {
            MOD_RS_FILE
        };
        let to = directory.join(path.name_without_extension()).join(name);
        transaction.add_file_system_edit(FileSystemEdit::Move {
            from: path,
            to: to.clone(),
        });
        Some(to)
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
        file.as_file()
            .is_some_and(|file| is_promotable_file(db, file))
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        let Some(path) = ctx.file.as_file().and_then(|file| file.path(ctx.db)) else {
            return;
        };
        promote_files(ctx.db, &mut ctx.transaction, &[path]);
    }
}

fn promote_files(db: &RoverDb, transaction: &mut PsiTransaction, elements: &[VfsPath]) {
    let files: Vec<RsFile> = elements
        .iter()
        .filter_map(|it| RsFile::from_file_id(db, db.vfs().file_id(it)?))
        .collect();
    for file in &files {
        RsPromoteModuleToDirectoryAction::expand_module(db, transaction, file);
    }
}

/// Whether `element` is a Rust file that is not yet a directory module: a non-`mod.rs` module
/// file, or a crate root other than `main.rs` of a binary, test, example or bench target.
fn is_promotable(db: &RoverDb, element: &VfsPath) -> bool {
    db.vfs()
        .file_id(element)
        .and_then(|file_id| RsFile::from_file_id(db, file_id))
        .is_some_and(|file| is_promotable_file(db, &file))
}

fn is_promotable_file(db: &RoverDb, file: &RsFile) -> bool {
    let is_main_rs = file.name(db).as_deref() == Some(MAIN_RS_FILE);
    if file.psi_node().is_crate_root(db) {
        !is_main_rs
            && file
                .containing_crate(db)
                .as_not_fake()
                .is_some_and(|it| is_promotable_target_kind(it.kind()))
    } else {
        !file.is_mod_rs_file(db)
    }
}

fn is_promotable_target_kind(kind: &TargetKind) -> bool {
    matches!(
        kind,
        TargetKind::Bin | TargetKind::Test | TargetKind::ExampleBin | TargetKind::Bench
    )
}
