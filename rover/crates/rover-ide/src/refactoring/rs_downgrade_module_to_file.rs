//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/RsDowngradeModuleToFile.kt

use rover_base::constants::MOD_RS_FILE;
use rover_base::vfs::{VfsPath, VirtualFile};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_db::edit::{FileSystemEdit, PsiTransaction};
use rover_db::files::FileKind;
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
        for element in elements {
            contract_module(ctx.db, &mut ctx.transaction, element);
        }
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
        file_path(db, file).is_some_and(|path| is_directory_mod(db, &path))
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        let Some(path) = file_path(ctx.db, &ctx.file) else {
            return;
        };
        contract_module(ctx.db, &mut ctx.transaction, &path);
    }
}

/// Moves the `mod.rs` file of `file_or_directory` next to its directory as `<directory>.rs`
/// and deletes the directory.
fn contract_module(db: &RoverDb, transaction: &mut PsiTransaction, file_or_directory: &VfsPath) {
    let vfs = db.vfs();
    let Some(file_or_directory_file) = vfs.find_file(file_or_directory) else {
        tracing::error!("can contract only files and directories: {file_or_directory:?}");
        return;
    };
    let (file, dir) = if file_or_directory_file.is_directory() {
        let children = file_or_directory_file.children();
        let [child] = children.as_slice() else {
            tracing::error!("expected a single file in {file_or_directory:?}");
            return;
        };
        (child.path(), file_or_directory.clone())
    } else {
        let Some(dir) = file_or_directory.parent() else {
            return;
        };
        (file_or_directory.clone(), dir)
    };
    let Some(dst) = dir.parent() else {
        return;
    };
    let to = dst.join(&format!("{}.rs", dir.name()));
    transaction.add_file_system_edit(FileSystemEdit::Move { from: file, to });
    transaction.add_file_system_edit(FileSystemEdit::Delete { path: dir });
}

/// Whether `element` is a `mod.rs` file alone in its directory, or a directory holding only a
/// `mod.rs` file.
fn is_directory_mod(db: &RoverDb, element: &VfsPath) -> bool {
    let vfs = db.vfs();
    let Some(file) = vfs.find_file(element) else {
        return false;
    };
    if file.is_directory() {
        let children = file.children();
        let [child] = children.as_slice() else {
            return false;
        };
        return child.name() == MOD_RS_FILE && is_rust_file(db, child);
    }
    file.name() == MOD_RS_FILE
        && is_rust_file(db, &file)
        && file
            .parent()
            .is_some_and(|directory| directory.children().len() == 1)
}

fn is_rust_file(db: &RoverDb, file: &VirtualFile<'_>) -> bool {
    db.file_data(file.file_id())
        .is_some_and(|data| data.kind() == FileKind::Rust)
}

fn file_path(db: &RoverDb, file: &RsFileBase) -> Option<VfsPath> {
    file.as_file()?.path(db)
}
