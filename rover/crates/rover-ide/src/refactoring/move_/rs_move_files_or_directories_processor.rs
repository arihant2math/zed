//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/RsMoveFilesOrDirectoriesProcessor.kt

use indexmap::IndexSet;
use rover_base::vfs::VfsPath;
use rover_core::psi::element::AnyRsMod;
use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxNode;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::refactoring::RefactoringContext;
use crate::refactoring::move_::common::{
    ElementToMove, RsMoveCommonProcessor, RsMoveCommonProcessorError, RsMoveUsageInfo,
};
use crate::refactoring::move_::rs_move_files_or_directories_handler::FileOrDirectory;

/// Notified after the move refactoring is completed.
pub trait MoveCallback {
    fn refactoring_completed(&mut self);
}

impl<F: FnMut()> MoveCallback for F {
    fn refactoring_completed(&mut self) {
        self()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RsMoveFilesOrDirectoriesError {
    #[error("File or directory {0} can't be moved")]
    CannotMove(String),
    #[error("Cannot move. Mod with same crate relative path already exists")]
    ModWithSamePathExists,
    #[error("Can't move {0}.\nIt is not included in module tree")]
    NotIncludedInModuleTree(String),
    #[error("Can't move {0}.\nIt is declared in more than one parent modules")]
    DeclaredInSeveralModules(String),
    #[error(
        "{0} had correct crateRelativePath before moving mod-declaration, but empty/null after move"
    )]
    EmptyCrateRelativePathAfterMove(String),
    #[error(transparent)]
    Common(#[from] RsMoveCommonProcessorError),
}

/// See overview of move refactoring in comment for [`RsMoveCommonProcessor`].
pub struct RsMoveFilesOrDirectoriesProcessor {
    files_or_directories_to_move: Vec<FileOrDirectory>,
    new_parent: VfsPath,
    target_mod: AnyRsMod,
    move_callback: Option<Box<dyn MoveCallback>>,
    done_callback: Option<Box<dyn FnOnce()>>,
    files_to_move: IndexSet<RsFile>,
    elements_to_move: Vec<ElementToMove>,
    common_processor: RsMoveCommonProcessor,
}

impl RsMoveFilesOrDirectoriesProcessor {
    pub fn new(
        db: &RoverDb,
        files_or_directories_to_move: Vec<FileOrDirectory>,
        new_parent: VfsPath,
        target_mod: AnyRsMod,
        move_callback: Option<Box<dyn MoveCallback>>,
        done_callback: Box<dyn FnOnce()>,
    ) -> Result<RsMoveFilesOrDirectoriesProcessor, RsMoveFilesOrDirectoriesError> {
        todo!()
    }

    pub fn find_usages(&self, db: &RoverDb) -> Vec<RsMoveUsageInfo> {
        self.common_processor.find_usages(db)
    }

    /// Returns whether the refactoring should proceed.
    pub fn preprocess_usages(
        &mut self,
        ctx: &mut RefactoringContext<'_>,
        usages: &[RsMoveUsageInfo],
    ) -> Result<bool, RsMoveFilesOrDirectoriesError> {
        todo!()
    }

    fn check_single_mod_declaration(
        &self,
        db: &RoverDb,
        usages: &[RsMoveUsageInfo],
    ) -> Result<(), RsMoveFilesOrDirectoriesError> {
        todo!()
    }

    pub fn perform_refactoring(
        &mut self,
        ctx: &mut RefactoringContext<'_>,
        usages: &[RsMoveUsageInfo],
    ) -> Result<(), RsMoveFilesOrDirectoriesError> {
        todo!()
    }

    /// Finds the usages of the files and performs the refactoring without a preview.
    pub fn run(
        &mut self,
        ctx: &mut RefactoringContext<'_>,
    ) -> Result<(), RsMoveFilesOrDirectoriesError> {
        let usages = self.find_usages(ctx.db);
        if self.preprocess_usages(ctx, &usages)? {
            self.perform_refactoring(ctx, &usages)?;
        }
        if let Some(done_callback) = self.done_callback.take() {
            done_callback();
        }
        Ok(())
    }

    fn move_files_and_mod_declarations(
        &mut self,
        ctx: &mut RefactoringContext<'_>,
        old_mod_declarations: &[RsMoveUsageInfo],
    ) -> Result<(), RsMoveFilesOrDirectoriesError> {
        todo!()
    }

    fn move_mod_declaration(
        &mut self,
        ctx: &mut RefactoringContext<'_>,
        old_mod_declarations_all: &[RsMoveUsageInfo],
    ) {
        todo!()
    }

    /// Moves the files and directories to `new_parent`.
    fn move_files_or_directories(&self, ctx: &mut RefactoringContext<'_>) {
        todo!()
    }
}

pub trait RsMoveFilesOrDirectoriesProcessorExt {
    fn insert_mod_decl(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        psi_factory: &RsPsiFactory,
        mod_decl: &SyntaxNode,
    );
}

impl RsMoveFilesOrDirectoriesProcessorExt for AnyRsMod {
    fn insert_mod_decl(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        psi_factory: &RsPsiFactory,
        mod_decl: &SyntaxNode,
    ) {
        todo!()
    }
}
