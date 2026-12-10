//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/RsMoveTopLevelItemsProcessor.kt

use indexmap::{IndexMap, IndexSet};
use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::stdext::MultiMap;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{
    AnyRsItemElement, AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiElement,
};
use rover_core::psi::ext::{RsItemsOwnerExt, RsMod, RsModRsItemsOwnerExt, RsNamedElement};
use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::namespace::NamespaceRsNamedElementExt;
use rover_db::RoverDb;
use rover_db::edit::{PsiTransaction, PsiTransactionError};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::{Indel, TextEdit};
use rustc_hash::{FxBuildHasher, FxHashSet};
use smol_str::SmolStr;

use crate::fixes::add_remaining_arms_fix::add_reformat_edit;
use crate::framework::hints::FileRange;
use crate::framework::refactoring::{RefactoringConflict, RefactoringContext};
use crate::refactoring::move_::common::{
    ElementToMove, MovedElements, RsMoveCommonProcessor, RsMoveError, RsMoveUsageInfo, RsMoveUtil,
};
use crate::refactoring::move_::rs_move_files_or_directories_processor::{
    copy_item, editor_for, live_sibling, moved_item_text, refactoring_conflicts,
};

/// See overview of move refactoring in comment for [`RsMoveCommonProcessor`].
pub struct RsMoveTopLevelItemsProcessor<'db> {
    items_to_move: IndexSet<AnyRsItemElement>,
    target_mod: AnyRsMod,
    search_for_references: bool,
    common_processor: RsMoveCommonProcessor<'db>,
}

impl<'db> RsMoveTopLevelItemsProcessor<'db> {
    pub fn new(
        db: &'db RoverDb,
        items_to_move: IndexSet<AnyRsItemElement>,
        target_mod: AnyRsMod,
        search_for_references: bool,
    ) -> Result<RsMoveTopLevelItemsProcessor<'db>, RsMoveError> {
        let elements_to_move = items_to_move
            .iter()
            .map(|item| ElementToMove::from_item(item.clone()))
            .collect();
        let common_processor =
            RsMoveCommonProcessor::new(db, elements_to_move, target_mod.clone())?;
        Ok(RsMoveTopLevelItemsProcessor {
            items_to_move,
            target_mod,
            search_for_references,
            common_processor,
        })
    }

    pub fn find_usages(&self, _db: &RoverDb) -> Vec<RsMoveUsageInfo> {
        if !self.search_for_references {
            return Vec::new();
        }
        self.common_processor.find_usages()
    }

    fn check_no_items_with_same_name(
        &self,
        db: &RoverDb,
        conflicts: &mut Vec<RefactoringConflict>,
    ) {
        if !self.search_for_references {
            return;
        }

        let mut target_mod_items: IndexMap<SmolStr, Vec<AnyRsNamedElement>> = IndexMap::new();
        for item in self.target_mod.expanded_items_except_impls_and_uses(db) {
            if let Some(item) = AnyRsNamedElement::from_psi_node(item.psi())
                && let Some(name) = item.name(db)
            {
                target_mod_items.entry(name).or_default().push(item);
            }
        }
        for item in &self.items_to_move {
            let Some(item) = AnyRsNamedElement::from_psi_node(item.psi()) else {
                continue;
            };
            let Some(name) = item.name(db) else {
                continue;
            };
            let namespaces = item.namespaces(db);
            let Some(items_existing) = target_mod_items.get(&name) else {
                continue;
            };
            for item_existing in items_existing {
                if item_existing.namespaces(db).intersects(namespaces) {
                    let message = format!("Target file already contains item with name {name}");
                    conflicts.push(match item_existing.psi().file_id() {
                        Some(file_id) => RefactoringConflict::at(
                            message,
                            FileRange {
                                file_id,
                                range: item_existing.text_range(),
                            },
                        ),
                        None => RefactoringConflict::new(message),
                    });
                }
            }
        }
    }

    /// Returns whether the refactoring should proceed.
    pub fn preprocess_usages(
        &mut self,
        ctx: &mut RefactoringContext<'_>,
        usages: &mut [RsMoveUsageInfo],
    ) -> bool {
        let db = ctx.db;
        let mut conflicts = Vec::new();
        self.check_no_items_with_same_name(db, &mut conflicts);
        let mut common_conflicts = MultiMap::new();
        if !self
            .common_processor
            .preprocess_usages(usages, &mut common_conflicts)
        {
            return false;
        }
        conflicts.extend(refactoring_conflicts(&common_conflicts));
        ctx.check_conflicts(conflicts)
    }

    pub fn perform_refactoring(
        &mut self,
        ctx: &mut RefactoringContext<'_>,
        usages: &mut [RsMoveUsageInfo],
    ) {
        let db = ctx.db;
        let RsMoveTopLevelItemsProcessor {
            items_to_move,
            target_mod,
            common_processor,
            ..
        } = self;
        let result = common_processor.perform_refactoring(
            usages,
            &mut ctx.transaction,
            |common_processor, transaction| {
                let elements =
                    Self::move_items(db, items_to_move, target_mod, common_processor, transaction)?;
                Ok(MovedElements {
                    elements,
                    moved_files: Vec::new(),
                })
            },
        );
        if let Err(error) = result {
            let message = error.to_string();
            tracing::error!("{message}");
            ctx.check_conflicts(vec![RefactoringConflict::new(message)]);
        }
    }

    /// Finds the usages of the items and performs the refactoring without a preview.
    pub fn run(&mut self, ctx: &mut RefactoringContext<'_>) {
        let mut usages = self.find_usages(ctx.db);
        if self.preprocess_usages(ctx, &mut usages) {
            self.perform_refactoring(ctx, &mut usages);
        }
    }

    /// Moves the items and returns them at their new locations.
    fn move_items(
        db: &RoverDb,
        items_to_move: &IndexSet<AnyRsItemElement>,
        target_mod: &AnyRsMod,
        common_processor: &RsMoveCommonProcessor<'db>,
        transaction: &mut PsiTransaction,
    ) -> Result<Vec<ElementToMove>, PsiTransactionError> {
        let psi_factory = RsPsiFactory::new();
        let mut items: Vec<&AnyRsItemElement> = items_to_move.iter().collect();
        items.sort_by_key(|item| item.text_range().start());
        let old_indents: Vec<Option<usize>> = items
            .iter()
            .map(|item| line_indent_width(&item.syntax(db)))
            .collect();

        let mut editors: IndexMap<FileId, SyntaxEditor, FxBuildHasher> = IndexMap::default();
        let mut deleted = FxHashSet::default();
        let mut mover = ItemMover {
            db,
            target_mod,
            common_processor,
            psi_factory: &psi_factory,
            last_whitespace: last_child_inner(db, target_mod)
                .filter(|last| last.kind() == SyntaxKind::WHITE_SPACE.raw()),
            needs_newline: false,
        };
        mover.needs_newline = mover.last_whitespace.is_none();
        for item in &items {
            mover.move_item(item, &mut editors, &mut deleted, transaction)?;
        }
        if mover.needs_newline {
            let editor = editor_for(&mut editors, &target_mod.syntax(db))?;
            RsMoveUtil::add_inner(db, editor, target_mod, psi_factory.create_newline().into());
        }
        let mut file_ids = Vec::new();
        for editor in editors.into_values() {
            file_ids.push(transaction.add_syntax_edit(editor)?);
        }

        // Postponed reformatting: the whitespace where the items were removed and around the
        // inserted items is reformatted.
        let mut reformat_ranges: IndexMap<FileId, Vec<TextRange>, FxBuildHasher> =
            IndexMap::default();
        for file_id in file_ids {
            let Some(edit) = transaction.pending_text_edit(file_id) else {
                continue;
            };
            let ranges: Vec<TextRange> = deleted
                .iter()
                .filter(|element| element_file_id(element) == Some(file_id))
                .filter_map(|element| map_offset_after_deletion(edit, element.text_range().end()))
                .map(TextRange::empty)
                .collect();
            reformat_ranges.insert(file_id, ranges);
        }
        transaction.commit_to_db(db)?;

        let target_file_id = current_mod(db, target_mod).and_then(|it| it.psi().file_id());
        if let Some(target_file_id) = target_file_id {
            let ranges = reformat_ranges.entry(target_file_id).or_default();
            for item in moved_items(db, target_mod, items.len())
                .into_iter()
                .flatten()
            {
                let range = item.text_range();
                ranges.push(TextRange::empty(range.start()));
                ranges.push(TextRange::empty(range.end()));
            }
        }
        for (file_id, ranges) in &reformat_ranges {
            add_reformat_edit(db, transaction, *file_id, ranges)?;
        }
        transaction.commit_to_db(db)?;

        // The lines of the moved items keep their indentation relative to the first one.
        if let Some(target_file_id) = target_file_id
            && let Some(moved) = moved_items(db, target_mod, items.len())
        {
            let indels: Vec<Indel> = moved
                .iter()
                .zip(&old_indents)
                .filter_map(|(item, old_indent)| {
                    let syntax = item.syntax(db);
                    let shift = line_indent_width(&syntax)? as isize - (*old_indent)? as isize;
                    Some(shift_indent_inside(&syntax, shift))
                })
                .flatten()
                .collect();
            if !indels.is_empty() {
                transaction.add_file_edit(target_file_id, TextEdit::from_indels(indels)?)?;
                transaction.commit_to_db(db)?;
            }
        }

        let moved = moved_items(db, target_mod, items.len());
        Ok(match moved {
            Some(moved) => moved.into_iter().map(ElementToMove::from_item).collect(),
            None => {
                tracing::error!("Can't find the moved items in {target_mod:?}");
                items
                    .into_iter()
                    .map(|item| ElementToMove::from_item(item.clone()))
                    .collect()
            }
        })
    }

    pub fn command_name(&self) -> String {
        RsBundle::message("command.name.move.items", &[])
    }
}

/// Moves items to the end of the target module.
struct ItemMover<'a, 'db> {
    db: &'a RoverDb,
    target_mod: &'a AnyRsMod,
    common_processor: &'a RsMoveCommonProcessor<'db>,
    psi_factory: &'a RsPsiFactory,
    /// The whitespace at the end of the target module the items are inserted before.
    last_whitespace: Option<SyntaxElement>,
    /// Whether the target module has no whitespace at its end and a newline has to be added
    /// after the moved items.
    needs_newline: bool,
}

impl ItemMover<'_, '_> {
    fn move_item(
        &mut self,
        item: &AnyRsItemElement,
        editors: &mut IndexMap<FileId, SyntaxEditor, FxBuildHasher>,
        deleted: &mut FxHashSet<SyntaxElement>,
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        let db = self.db;
        let text = moved_item_text(db, self.common_processor, item, transaction)?;

        let item_syntax = item.syntax(db);
        let item_element = SyntaxElement::from(item_syntax.clone());
        let is_whitespace =
            |element: &SyntaxElement| element.kind() == SyntaxKind::WHITE_SPACE.raw();
        let space = live_sibling(&item_element, deleted, false)
            .filter(is_whitespace)
            .or_else(|| live_sibling(&item_element, deleted, true).filter(is_whitespace));
        let space_copy: SyntaxElement = match &space {
            Some(space) => self.psi_factory.create_whitespace(&space.text()).into(),
            None => self.psi_factory.create_newline().into(),
        };
        let item_new = copy_item(db, self.psi_factory, item, &text);

        let target_editor = editor_for(editors, &self.target_mod.syntax(db))?;
        match &self.last_whitespace {
            Some(last_whitespace) => target_editor
                .insert_all_before(last_whitespace.clone(), vec![space_copy, item_new.into()]),
            None => {
                RsMoveUtil::add_inner(db, target_editor, self.target_mod, space_copy);
                RsMoveUtil::add_inner(db, target_editor, self.target_mod, item_new.into());
            }
        }

        let editor = editor_for(editors, &item_syntax)?;
        if let Some(space) = space {
            deleted.insert(space.clone());
            editor.delete(space);
        }
        deleted.insert(item_element.clone());
        editor.delete(item_element);
        Ok(())
    }
}

/// The last `count` items of the target module in the current version of its file, the moved
/// items.
fn moved_items(db: &RoverDb, target_mod: &AnyRsMod, count: usize) -> Option<Vec<AnyRsItemElement>> {
    current_mod(db, target_mod)
        .map(|target_mod| target_mod.children_of_type::<AnyRsItemElement>(db))
        .filter(|children| children.len() >= count)
        .map(|children| children[children.len() - count..].to_vec())
}

/// The width of the indentation of the line `node` starts on, `None` if `node` isn't the first
/// thing on the line.
fn line_indent_width(node: &SyntaxNode) -> Option<usize> {
    let whitespace = node.prev_sibling_or_token()?.into_token()?;
    if whitespace.kind() != SyntaxKind::WHITE_SPACE.raw() {
        return None;
    }
    let (_, indent) = whitespace.text().rsplit_once('\n')?;
    Some(indent_width(indent))
}

fn indent_width(indent: &str) -> usize {
    indent
        .chars()
        .map(|c| if c == '\t' { INDENT_SIZE } else { 1 })
        .sum()
}

const INDENT_SIZE: usize = 4;

/// The edits shifting the indentation of the lines of `node` but the first one by `shift`
/// columns, IntelliJ's `shiftIndentInside`. Blank lines and lines starting inside other tokens
/// than whitespace, e.g. string literals, are kept.
fn shift_indent_inside(node: &SyntaxNode, shift: isize) -> Vec<Indel> {
    if shift == 0 {
        return Vec::new();
    }
    let mut indels = Vec::new();
    for token in node
        .descendants_with_tokens()
        .filter_map(SyntaxElement::into_token)
    {
        if token.kind() != SyntaxKind::WHITE_SPACE.raw() {
            continue;
        }
        let Some((before, indent)) = token.text().rsplit_once('\n') else {
            continue;
        };
        let new_indent = " ".repeat((indent_width(indent) as isize + shift).max(0) as usize);
        if new_indent == indent {
            continue;
        }
        let range = TextRange::at(
            token.text_range().start() + TextSize::of(before) + TextSize::new(1),
            TextSize::of(indent),
        );
        indels.push(Indel::replace(range, new_indent));
    }
    indels
}

fn element_file_id(element: &SyntaxElement) -> Option<FileId> {
    match element {
        SyntaxElement::Node(node) => node.file_id(),
        SyntaxElement::Token(token) => token.parent()?.file_id(),
    }
}

/// Maps `offset`, the end of a range `edit` deletes, to the text after `edit`.
fn map_offset_after_deletion(edit: &TextEdit, offset: TextSize) -> Option<TextSize> {
    let mut delta = 0i64;
    for indel in edit.iter() {
        let delete = indel.delete;
        if delete.start() >= offset && !(delete.start() == offset && delete.is_empty()) {
            break;
        }
        if delete.end() >= offset {
            let start = i64::from(u32::from(delete.start())) + delta;
            return u32::try_from(start).ok().map(TextSize::new);
        }
        delta +=
            i64::from(u32::from(TextSize::of(&indel.insert))) - i64::from(u32::from(delete.len()));
    }
    let offset = i64::from(u32::from(offset)) + delta;
    u32::try_from(offset).ok().map(TextSize::new)
}

/// The module in the current version of its file.
fn current_mod(db: &RoverDb, module: &AnyRsMod) -> Option<AnyRsMod> {
    match module {
        AnyRsMod::File(file) => RsFile::from_file_id(db, file.file_id()?).map(AnyRsMod::from),
        AnyRsMod::ModItem(_) => {
            let name = module.mod_name(db)?;
            current_mod(db, &module.super_(db)?)?.get_child_module(db, &name)
        }
    }
}

/// The last element inside the braces of an inline module, the last child of a file.
fn last_child_inner(db: &RoverDb, module: &AnyRsMod) -> Option<SyntaxElement> {
    match module {
        AnyRsMod::ModItem(mod_item) => mod_item.syntax_node(db).rbrace()?.prev_sibling_or_token(),
        AnyRsMod::File(file) => file.syntax(db).last_child_or_token(),
    }
}
