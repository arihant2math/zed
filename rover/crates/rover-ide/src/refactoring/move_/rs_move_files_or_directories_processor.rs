//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/RsMoveFilesOrDirectoriesProcessor.kt

use indexmap::{IndexMap, IndexSet};
use rover_base::ids::FileId;
use rover_base::stdext::MultiMap;
use rover_base::text::TextRange;
use rover_base::vfs::VfsPath;
use rover_core::psi::element::{AnyRsElement, AnyRsItemElement, AnyRsMod, PsiElement, PsiNode};
use rover_core::psi::ext::{RsItemsOwnerExt, RsMod, RsModRsItemsOwnerExt, RsQualifiedNamedElement};
use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_db::edit::{FileSystemEdit, PsiTransaction, PsiTransactionError};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsModDeclItem, RsUseItem};
use rover_syntax::parser::{SpaceRequirements, space_existence_type_between_tokens};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};

use crate::fixes::add_remaining_arms_fix::{add_reformat_edit, changed_ranges};
use crate::framework::hints::FileRange;
use crate::framework::refactoring::{RefactoringConflict, RefactoringContext};
use crate::refactoring::move_::common::{
    ElementToMove, MovedElements, RsModDeclUsageInfo, RsMoveCommonProcessor, RsMoveError,
    RsMoveUsageInfo,
};
use crate::refactoring::move_::rs_move_files_or_directories_handler::FileOrDirectory;
use crate::utils::import::ImportUtilsListExt;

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
    #[error("Cannot place directory into itself.")]
    DirectoryIntoItself,
    #[error("Cannot place directory into its subdirectory.")]
    DirectoryIntoSubdirectory,
    #[error("{name} already exists in directory {directory}")]
    AlreadyExists { name: String, directory: String },
    #[error(transparent)]
    Common(#[from] RsMoveError),
    #[error(transparent)]
    Transaction(#[from] PsiTransactionError),
}

/// See overview of move refactoring in comment for [`RsMoveCommonProcessor`].
pub struct RsMoveFilesOrDirectoriesProcessor<'db> {
    files_or_directories_to_move: Vec<FileOrDirectory>,
    new_parent: VfsPath,
    target_mod: AnyRsMod,
    move_callback: Option<Box<dyn MoveCallback>>,
    done_callback: Option<Box<dyn FnOnce()>>,
    files_to_move: IndexSet<RsFile>,
    elements_to_move: Vec<ElementToMove>,
    common_processor: RsMoveCommonProcessor<'db>,
}

impl<'db> RsMoveFilesOrDirectoriesProcessor<'db> {
    pub fn new(
        db: &'db RoverDb,
        files_or_directories_to_move: Vec<FileOrDirectory>,
        new_parent: VfsPath,
        target_mod: AnyRsMod,
        move_callback: Option<Box<dyn MoveCallback>>,
        done_callback: Box<dyn FnOnce()>,
    ) -> Result<RsMoveFilesOrDirectoriesProcessor<'db>, RsMoveFilesOrDirectoriesError> {
        let mut files_to_move = IndexSet::new();
        for element in &files_or_directories_to_move {
            // `RsMoveFilesOrDirectoriesHandler::can_move` checks that the element can be adjusted
            let file = element.adjust_for_move(db).ok_or_else(|| {
                RsMoveFilesOrDirectoriesError::CannotMove(element.path().to_string())
            })?;
            files_to_move.insert(file);
        }
        let elements_to_move: Vec<ElementToMove> = files_to_move
            .iter()
            .map(|file| ElementToMove::ModToMove(AnyRsMod::from(file.clone())))
            .collect();
        let common_processor =
            RsMoveCommonProcessor::new(db, elements_to_move.clone(), target_mod.clone())?;

        for file in &files_to_move {
            let Some(mod_name) = AnyRsMod::from(file.clone()).mod_name(db) else {
                continue;
            };
            if target_mod.get_child_module(db, &mod_name).is_some() {
                return Err(RsMoveFilesOrDirectoriesError::ModWithSamePathExists);
            }
        }

        Ok(RsMoveFilesOrDirectoriesProcessor {
            files_or_directories_to_move,
            new_parent,
            target_mod,
            move_callback,
            done_callback: Some(done_callback),
            files_to_move,
            elements_to_move,
            common_processor,
        })
    }

    pub fn find_usages(&self, _db: &RoverDb) -> Vec<RsMoveUsageInfo> {
        self.common_processor.find_usages()
    }

    /// Returns whether the refactoring should proceed.
    pub fn preprocess_usages(
        &mut self,
        ctx: &mut RefactoringContext<'_>,
        usages: &mut [RsMoveUsageInfo],
    ) -> Result<bool, RsMoveFilesOrDirectoriesError> {
        let db = ctx.db;
        self.check_single_mod_declaration(db, usages)?;
        let mut conflicts = MultiMap::new();
        if !self
            .common_processor
            .preprocess_usages(usages, &mut conflicts)
        {
            return Ok(false);
        }
        Ok(ctx.check_conflicts(refactoring_conflicts(&conflicts)))
    }

    fn check_single_mod_declaration(
        &self,
        db: &RoverDb,
        usages: &[RsMoveUsageInfo],
    ) -> Result<(), RsMoveFilesOrDirectoriesError> {
        let mut mod_declarations_by_file: FxHashMap<&RsFile, usize> = FxHashMap::default();
        for usage in usages {
            if let RsMoveUsageInfo::RsModDeclUsageInfo(usage) = usage {
                *mod_declarations_by_file.entry(&usage.file).or_default() += 1;
            }
        }
        for file in &self.files_to_move {
            let name = file.name(db).unwrap_or_default();
            match mod_declarations_by_file.get(file) {
                None => {
                    return Err(RsMoveFilesOrDirectoriesError::NotIncludedInModuleTree(name));
                }
                Some(&count) if count > 1 => {
                    return Err(RsMoveFilesOrDirectoriesError::DeclaredInSeveralModules(
                        name,
                    ));
                }
                Some(_) => {}
            }
        }
        Ok(())
    }

    pub fn perform_refactoring(
        &mut self,
        ctx: &mut RefactoringContext<'_>,
        usages: &mut [RsMoveUsageInfo],
    ) -> Result<(), RsMoveFilesOrDirectoriesError> {
        let db = ctx.db;
        let old_mod_declarations: Vec<RsModDeclUsageInfo> = usages
            .iter()
            .filter_map(|usage| match usage {
                RsMoveUsageInfo::RsModDeclUsageInfo(usage) => Some(usage.clone()),
                RsMoveUsageInfo::RsPathUsageInfo(_) => None,
            })
            .collect();
        for element in &self.files_or_directories_to_move {
            check_move(db, element, &self.new_parent)?;
        }

        let RsMoveFilesOrDirectoriesProcessor {
            files_or_directories_to_move,
            new_parent,
            target_mod,
            files_to_move,
            elements_to_move,
            common_processor,
            ..
        } = self;
        let mut moved_files = None;
        let mut failure = None;
        common_processor.perform_refactoring(
            usages,
            &mut ctx.transaction,
            |common, transaction| {
                let moved = move_files_and_mod_declarations(
                    db,
                    common,
                    target_mod,
                    files_or_directories_to_move,
                    new_parent,
                    files_to_move,
                    &old_mod_declarations,
                    transaction,
                );
                match moved {
                    Ok((files, file_moves)) => {
                        let elements = files
                            .iter()
                            .map(|file| ElementToMove::ModToMove(AnyRsMod::from(file.clone())))
                            .collect();
                        moved_files = Some(files);
                        Ok(MovedElements {
                            elements,
                            moved_files: file_moves,
                        })
                    }
                    Err(RsMoveFilesOrDirectoriesError::Transaction(error)) => Err(error),
                    Err(error) => {
                        failure = Some(error);
                        Ok(MovedElements {
                            elements: elements_to_move.clone(),
                            moved_files: Vec::new(),
                        })
                    }
                }
            },
        )?;
        if let Some(error) = failure {
            return Err(error);
        }
        if let Some(files) = moved_files {
            *elements_to_move = files
                .iter()
                .map(|file| ElementToMove::ModToMove(AnyRsMod::from(file.clone())))
                .collect();
            *files_to_move = files;
        }
        if let Some(move_callback) = &mut self.move_callback {
            move_callback.refactoring_completed();
        }
        Ok(())
    }

    /// Finds the usages of the files and performs the refactoring without a preview.
    pub fn run(
        &mut self,
        ctx: &mut RefactoringContext<'_>,
    ) -> Result<(), RsMoveFilesOrDirectoriesError> {
        let mut usages = self.find_usages(ctx.db);
        if self.preprocess_usages(ctx, &mut usages)? {
            self.perform_refactoring(ctx, &mut usages)?;
        }
        if let Some(done_callback) = self.done_callback.take() {
            done_callback();
        }
        Ok(())
    }
}

/// The old and new ids of moved files.
type FileMoves = Vec<(FileId, FileId)>;

/// Moves the mod declarations and the files, and returns the moved files at their new locations
/// together with the old and new ids of all moved files.
#[expect(clippy::too_many_arguments)]
fn move_files_and_mod_declarations(
    db: &RoverDb,
    common: &RsMoveCommonProcessor<'_>,
    target_mod: &AnyRsMod,
    files_or_directories_to_move: &[FileOrDirectory],
    new_parent: &VfsPath,
    files_to_move: &IndexSet<RsFile>,
    old_mod_declarations: &[RsModDeclUsageInfo],
    transaction: &mut PsiTransaction,
) -> Result<(IndexSet<RsFile>, FileMoves), RsMoveFilesOrDirectoriesError> {
    let edited_files =
        move_mod_declaration(db, common, target_mod, old_mod_declarations, transaction)?;
    let changed: Vec<(FileId, Vec<TextRange>)> = edited_files
        .into_iter()
        .filter_map(|file_id| {
            let edit = transaction.pending_text_edit(file_id)?;
            Some((file_id, changed_ranges(edit)))
        })
        .collect();
    transaction.commit_to_db(db)?;
    for (file_id, ranges) in changed {
        add_reformat_edit(db, transaction, file_id, &ranges)?;
    }
    let moves =
        move_files_or_directories(db, transaction, files_or_directories_to_move, new_parent)?;
    transaction.commit_to_db(db)?;

    let mut moved_files = IndexSet::new();
    for file in files_to_move {
        let old_path = file.path(db);
        let path = old_path
            .as_ref()
            .map(|old_path| moves.get(old_path).unwrap_or(old_path));
        let moved_file = path
            .and_then(|path| db.vfs().find_file(path))
            .and_then(|file| RsFile::from_file_id(db, file.file_id()))
            .ok_or_else(|| {
                RsMoveFilesOrDirectoriesError::CannotMove(file.name(db).unwrap_or_default())
            })?;
        let crate_relative_path = AnyRsMod::from(moved_file.clone()).crate_relative_path(db);
        if crate_relative_path.is_none_or(|path| path.is_empty()) {
            return Err(
                RsMoveFilesOrDirectoriesError::EmptyCrateRelativePathAfterMove(
                    moved_file.name(db).unwrap_or_default(),
                ),
            );
        }
        moved_files.insert(moved_file);
    }
    let vfs = db.vfs();
    let file_moves = moves
        .iter()
        .filter_map(|(from, to)| Some((vfs.file_id(from)?, vfs.file_id(to)?)))
        .collect();
    Ok((moved_files, file_moves))
}

fn move_mod_declaration(
    db: &RoverDb,
    common: &RsMoveCommonProcessor<'_>,
    target_mod: &AnyRsMod,
    old_mod_declarations_all: &[RsModDeclUsageInfo],
    transaction: &mut PsiTransaction,
) -> Result<Vec<FileId>, PsiTransactionError> {
    let psi_factory = RsPsiFactory::new();
    let mut old_mod_declarations_by_file: IndexMap<&RsFile, Vec<&RsModDeclUsageInfo>> =
        IndexMap::new();
    for usage in old_mod_declarations_all {
        old_mod_declarations_by_file
            .entry(&usage.file)
            .or_default()
            .push(usage);
    }

    let mut editors: IndexMap<FileId, SyntaxEditor, FxBuildHasher> = IndexMap::default();
    let mut deleted = FxHashSet::default();
    let mut new_mod_declarations = Vec::new();
    for old_mod_declarations in old_mod_declarations_by_file.into_values() {
        let [old_mod_declaration] = old_mod_declarations.as_slice() else {
            tracing::error!("Expected a single mod declaration of a moved file");
            continue;
        };
        let old_mod_declaration = &old_mod_declaration.element;
        let item = AnyRsItemElement::ModDeclItem(old_mod_declaration.clone());
        let text = moved_item_text(db, common, &item, transaction)?;
        new_mod_declarations.push(copy_item(db, &psi_factory, &item, &text));

        let old_syntax = old_mod_declaration.syntax(db);
        let editor = editor_for(&mut editors, &old_syntax)?;
        delete_with_whitespace(editor, &old_syntax, &mut deleted);
    }
    if !new_mod_declarations.is_empty() {
        let editor = editor_for(&mut editors, &target_mod.syntax(db))?;
        insert_mod_decls(db, editor, &psi_factory, target_mod, &new_mod_declarations);
    }
    editors
        .into_values()
        .map(|editor| transaction.add_syntax_edit(editor))
        .collect()
}

/// Deletes `element` together with the whitespace that separated it from its siblings, so that
/// no blank line is left behind. `deleted` contains the elements deleted from the tree before.
fn delete_with_whitespace(
    editor: &mut SyntaxEditor,
    element: &SyntaxNode,
    deleted: &mut FxHashSet<SyntaxElement>,
) {
    let element = SyntaxElement::from(element.clone());
    let whitespace = |sibling: Option<SyntaxElement>| {
        sibling.filter(|sibling| sibling.kind() == SyntaxKind::WHITE_SPACE.raw())
    };
    let previous = whitespace(live_sibling(&element, deleted, false));
    let next = whitespace(live_sibling(&element, deleted, true));
    let line_breaks = |whitespace: &SyntaxElement| whitespace.text().matches('\n').count();
    let whitespace = match (previous, next) {
        (Some(previous), Some(next)) => {
            if line_breaks(&next) < line_breaks(&previous) {
                Some(next)
            } else {
                Some(previous)
            }
        }
        (previous, next) => previous.or(next),
    };
    deleted.insert(element.clone());
    editor.delete(element);
    if let Some(whitespace) = whitespace {
        deleted.insert(whitespace.clone());
        editor.delete(whitespace);
    }
}

/// The sibling of `element` ignoring the siblings that are `deleted`.
pub(crate) fn live_sibling(
    element: &SyntaxElement,
    deleted: &FxHashSet<SyntaxElement>,
    next: bool,
) -> Option<SyntaxElement> {
    let step = |element: &SyntaxElement| {
        if next {
            element.next_sibling_or_token()
        } else {
            element.prev_sibling_or_token()
        }
    };
    let mut sibling = step(element);
    while let Some(current) = &sibling {
        if !deleted.contains(current) {
            break;
        }
        sibling = step(current);
    }
    sibling
}

pub(crate) fn editor_for<'a>(
    editors: &'a mut IndexMap<FileId, SyntaxEditor, FxBuildHasher>,
    node: &SyntaxNode,
) -> Result<&'a mut SyntaxEditor, PsiTransactionError> {
    let file_id = node.file_id().ok_or(PsiTransactionError::DetachedTree)?;
    Ok(editors
        .entry(file_id)
        .or_insert_with(|| SyntaxEditor::new(node.clone())))
}

/// A copy of `item` with `text`, its text after the update of its visibility.
pub(crate) fn copy_item(
    db: &RoverDb,
    psi_factory: &RsPsiFactory,
    item: &AnyRsItemElement,
    text: &str,
) -> SyntaxNode {
    let item_syntax = item.syntax(db);
    if item_syntax.text() == text {
        return item_syntax;
    }
    psi_factory
        .create_file(text)
        .syntax_node(db)
        .syntax()
        .children()
        .next()
        .unwrap_or(item_syntax)
}

/// Updates the visibility of the moved `item` and returns its new text. The edits of the item
/// itself are not added to `transaction` because the item is deleted from its old place, the
/// other edits are.
pub(crate) fn moved_item_text(
    db: &RoverDb,
    common: &RsMoveCommonProcessor<'_>,
    item: &AnyRsItemElement,
    transaction: &mut PsiTransaction,
) -> Result<String, PsiTransactionError> {
    let mut visibility_edits = PsiTransaction::new();
    common.update_moved_item_visibility(item, &mut visibility_edits)?;
    let edit = visibility_edits.into_workspace_edit();

    let mut text = item.text(db);
    let item_file = item.psi().file_id();
    let item_range = item.text_range();
    for (file_id, file_edit) in edit.text_edits {
        if Some(file_id) != item_file {
            transaction.add_file_edit(file_id, file_edit)?;
            continue;
        }
        let (inside, outside): (Vec<_>, Vec<_>) =
            file_edit.into_indels().into_iter().partition(|indel| {
                item_range.contains_range(indel.delete)
                    && !(indel.delete.is_empty()
                        && !item_range.is_empty()
                        && indel.delete.start() == item_range.end())
            });
        for indel in inside.iter().rev() {
            if let Some(range) = indel.delete.relative_to(item_range) {
                text.replace_range(std::ops::Range::<usize>::from(range), &indel.insert);
            }
        }
        if !outside.is_empty() {
            transaction.add_file_edit(file_id, TextEdit::from_indels(outside)?)?;
        }
    }
    for file_system_edit in edit.file_system_edits {
        transaction.add_file_system_edit(file_system_edit);
    }
    Ok(text)
}

/// The conflicts for the platform's `showConflicts` dialog.
pub(crate) fn refactoring_conflicts(
    conflicts: &MultiMap<AnyRsElement, String>,
) -> Vec<RefactoringConflict> {
    conflicts
        .iter()
        .flat_map(|(element, messages)| {
            let location = element.psi().file_id().map(|file_id| FileRange {
                file_id,
                range: element.text_range(),
            });
            messages.iter().map(move |message| match location {
                Some(location) => RefactoringConflict::at(message.as_str(), location),
                None => RefactoringConflict::new(message.as_str()),
            })
        })
        .collect()
}

/// IntelliJ's `MoveFilesOrDirectoriesUtil.checkMove`.
pub(crate) fn check_move(
    db: &RoverDb,
    element: &FileOrDirectory,
    new_parent: &VfsPath,
) -> Result<(), RsMoveFilesOrDirectoriesError> {
    let FileOrDirectory::Directory(directory) = element else {
        return Ok(());
    };
    if new_parent == directory {
        return Err(RsMoveFilesOrDirectoriesError::DirectoryIntoItself);
    }
    if new_parent.starts_with(directory) {
        return Err(RsMoveFilesOrDirectoriesError::DirectoryIntoSubdirectory);
    }
    if db
        .vfs()
        .find_file(&new_parent.join(directory.name()))
        .is_some()
    {
        return Err(RsMoveFilesOrDirectoriesError::AlreadyExists {
            name: directory.name().to_owned(),
            directory: new_parent.to_string(),
        });
    }
    Ok(())
}

/// Moves the files and directories to `new_parent`, returns the new paths of the moved files.
/// Files that already exist in `new_parent` are not moved.
pub(crate) fn move_files_or_directories(
    db: &RoverDb,
    transaction: &mut PsiTransaction,
    elements: &[FileOrDirectory],
    new_parent: &VfsPath,
) -> Result<IndexMap<VfsPath, VfsPath>, RsMoveFilesOrDirectoriesError> {
    let vfs = db.vfs();
    let mut moves = IndexMap::new();
    for element in elements {
        check_move(db, element, new_parent)?;
        let destination = new_parent.join(element.path().name());
        match element {
            FileOrDirectory::File(path) => {
                let is_in_new_parent = path.parent().as_ref() == Some(new_parent);
                if is_in_new_parent || vfs.find_file(&destination).is_some() {
                    continue;
                }
                moves.insert(path.clone(), destination.clone());
            }
            FileOrDirectory::Directory(directory) => {
                let Some(directory_file) = vfs.find_file(directory) else {
                    continue;
                };
                let mut files = Vec::new();
                collect_files(&directory_file.children(), &mut files);
                for file in files {
                    if let Some(relative_path) = file.relative_to(directory) {
                        moves.insert(file, destination.join(&relative_path));
                    }
                }
            }
        }
        transaction.add_file_system_edit(FileSystemEdit::Move {
            from: element.path().clone(),
            to: destination,
        });
    }
    Ok(moves)
}

fn collect_files(files: &[rover_base::vfs::VirtualFile<'_>], result: &mut Vec<VfsPath>) {
    for file in files {
        if file.is_directory() {
            collect_files(&file.children(), result);
        } else {
            result.push(file.path());
        }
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
        insert_mod_decls(
            db,
            editor,
            psi_factory,
            self,
            std::slice::from_ref(mod_decl),
        );
    }
}

/// Inserts the mod declarations after the last mod declaration (or `use` item) of `module`, or
/// before its first item, like repeated calls of
/// [`RsMoveFilesOrDirectoriesProcessorExt::insert_mod_decl`] do. The whitespace around them is
/// left to the formatter.
fn insert_mod_decls(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    psi_factory: &RsPsiFactory,
    module: &AnyRsMod,
    mod_decls: &[SyntaxNode],
) {
    let mut new: Vec<SyntaxElement> = mod_decls.iter().cloned().map(Into::into).collect();
    let mod_decl_items = module.children_of_type::<PsiNode<RsModDeclItem>>(db);
    let use_items = module.children_of_type::<PsiNode<RsUseItem>>(db);
    let anchor = match mod_decl_items.last_element(db) {
        Some(anchor) => Some(anchor.syntax(db)),
        None => use_items.last_element(db).map(|anchor| anchor.syntax(db)),
    };
    if let Some(anchor) = anchor {
        let is_last = SyntaxElement::from(anchor.clone())
            .next_sibling_or_token()
            .is_none();
        if is_last {
            new.push(psi_factory.create_newline().into());
        }
        insert_separator(psi_factory, anchor.last_token(), &mut new);
        editor.insert_all_after(anchor, new);
        return;
    }

    let first_item = module
        .first_item(db)
        .map(|first_item| SyntaxElement::from(first_item.syntax(db)))
        .or_else(|| match module {
            AnyRsMod::ModItem(mod_item) => {
                mod_item.syntax_node(db).rbrace().map(SyntaxElement::from)
            }
            AnyRsMod::File(_) => None,
        });
    match first_item {
        Some(first_item) => {
            insert_separator(psi_factory, first_item.prev_token(), &mut new);
            editor.insert_all_before(first_item, new);
        }
        None => {
            let syntax = module.syntax(db);
            new.push(psi_factory.create_newline().into());
            insert_separator(psi_factory, syntax.last_token(), &mut new);
            for element in new {
                editor.append_child(&syntax, element);
            }
        }
    }
}

/// Prepends to the inserted elements `new` the whitespace they need to be separated from the
/// preceding token `left`, like IntelliJ's `CodeEditUtil` does when adding elements.
fn insert_separator(
    psi_factory: &RsPsiFactory,
    left: Option<SyntaxToken>,
    new: &mut Vec<SyntaxElement>,
) {
    let right = match new.first() {
        Some(SyntaxElement::Node(node)) => node.first_token(),
        Some(SyntaxElement::Token(token)) => Some(token.clone()),
        None => None,
    };
    let (Some(left), Some(right)) = (left, right) else {
        return;
    };
    let separator = match space_existence_type_between_tokens(&left.into(), &right.into()) {
        SpaceRequirements::MustLineBreak => psi_factory.create_newline(),
        SpaceRequirements::Must => psi_factory.create_whitespace(" "),
        SpaceRequirements::May | SpaceRequirements::MustNot => return,
    };
    new.insert(0, separator.into());
}

#[cfg(test)]
mod tests {
    use rover_syntax::ast_traits::AstNode;
    use rover_syntax::generated::nodes::RsModItem;

    use super::*;

    fn with_mod_decl_inserted(db: &RoverDb, code: &str, inline_mod: bool) -> String {
        let psi_factory = RsPsiFactory::new();
        let file = psi_factory.create_file(code);
        let module = if inline_mod {
            let mod_item = file
                .syntax_node(db)
                .syntax()
                .descendants()
                .find_map(RsModItem::cast)
                .unwrap();
            AnyRsMod::ModItem(PsiNode::new(mod_item))
        } else {
            AnyRsMod::from(file.clone())
        };
        let mod_decl = psi_factory.create_mod_decl_item("foo");
        let mut editor = SyntaxEditor::new(module.syntax(db));
        module.insert_mod_decl(db, &mut editor, &psi_factory, mod_decl.syntax());
        editor.finish_text_edit().apply(code)
    }

    #[test]
    fn mod_decl_is_inserted_after_last_mod_decl() {
        let db = RoverDb::new();
        assert_eq!(
            with_mod_decl_inserted(&db, "use a::b;\nmod x;\nfn f() {}\n", false),
            "use a::b;\nmod x;mod foo;\nfn f() {}\n"
        );
    }

    #[test]
    fn mod_decl_is_inserted_after_last_use_item() {
        let db = RoverDb::new();
        assert_eq!(
            with_mod_decl_inserted(&db, "use a::b;\nfn f() {}\n", false),
            "use a::b;mod foo;\nfn f() {}\n"
        );
    }

    #[test]
    fn newline_is_added_when_mod_decl_is_last() {
        let db = RoverDb::new();
        assert_eq!(
            with_mod_decl_inserted(&db, "mod x;", false),
            "mod x;mod foo;\n"
        );
    }

    #[test]
    fn mod_decl_is_inserted_before_first_item() {
        let db = RoverDb::new();
        assert_eq!(
            with_mod_decl_inserted(&db, "fn f() {}\n", false),
            "mod foo;fn f() {}\n"
        );
        assert_eq!(with_mod_decl_inserted(&db, "", false), "mod foo;\n");
    }

    #[test]
    fn mod_decl_is_separated_from_preceding_comment() {
        let db = RoverDb::new();
        assert_eq!(
            with_mod_decl_inserted(&db, "//! comment", false),
            "//! comment\nmod foo;\n"
        );
    }

    #[test]
    fn mod_decl_is_inserted_into_empty_inline_mod() {
        let db = RoverDb::new();
        assert_eq!(
            with_mod_decl_inserted(&db, "mod m {}", true),
            "mod m {mod foo;}"
        );
    }

    fn with_deleted(code: &str, name: &str) -> String {
        let psi_factory = RsPsiFactory::new();
        let db = RoverDb::new();
        let root = psi_factory.create_file(code).syntax_node(&db);
        let mod_decl = root
            .syntax()
            .children()
            .find(|node| node.text().contains(name))
            .unwrap();
        let mut editor = SyntaxEditor::new(mod_decl.clone());
        delete_with_whitespace(&mut editor, &mod_decl, &mut FxHashSet::default());
        editor.finish_text_edit().apply(code)
    }

    #[test]
    fn deleting_item_removes_whitespace() {
        assert_eq!(
            with_deleted("mod a;\nmod b;\nmod c;\n", "b"),
            "mod a;\nmod c;\n"
        );
        assert_eq!(with_deleted("mod a;\nmod b;\n", "a"), "mod b;\n");
        assert_eq!(with_deleted("mod a;\nmod b;", "b"), "mod a;");
        assert_eq!(
            with_deleted("mod a;\n\nmod b;\nmod c;\n", "b"),
            "mod a;\n\nmod c;\n"
        );
    }
}
