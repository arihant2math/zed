//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/changeSignature/RsChangeSignatureProcessor.kt

use indexmap::IndexMap;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_db::RoverDb;
use rover_db::edit::{PsiTransaction, PsiTransactionError};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsCallExpr, RsFunction, RsMethodCall, RsPath};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode, TokenAtOffset};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::{Indel, TextEdit};
use rustc_hash::FxBuildHasher;

use crate::fixes::add_remaining_arms_fix::{inserted_ranges, reformat_edit};
use crate::framework::refactoring::RefactoringUi;
use crate::refactoring::change_signature::{
    RsChangeFunctionSignatureConfig, RsChangeSignatureUsageProcessor, RsFunctionUsage,
    RsFunctionUsageKind, RsSignatureChangeInfo,
};

/// Runs the change signature refactoring: finds the usages, checks for conflicts and changes
/// the function and its usages through [`RsChangeSignatureUsageProcessor`].
#[derive(Debug, Clone)]
pub struct RsChangeSignatureProcessor {
    pub change_info: RsSignatureChangeInfo,
    usage_processor: RsChangeSignatureUsageProcessor,
}

impl RsChangeSignatureProcessor {
    pub fn new(change_info: RsSignatureChangeInfo) -> RsChangeSignatureProcessor {
        RsChangeSignatureProcessor {
            change_info,
            usage_processor: RsChangeSignatureUsageProcessor,
        }
    }

    pub fn find_usages(&self, db: &RoverDb) -> Vec<RsFunctionUsage> {
        self.usage_processor.find_usages(db, &self.change_info)
    }

    /// Collects the conflicts of the refactoring and asks `ui` whether to proceed despite
    /// them. Without a UI, the refactoring proceeds only if there are no conflicts.
    pub fn preprocess_usages(
        &self,
        db: &RoverDb,
        usages: &[RsFunctionUsage],
        ui: Option<&mut dyn RefactoringUi>,
    ) -> bool {
        let conflicts = self
            .usage_processor
            .find_conflicts(db, &self.change_info, usages);
        if conflicts.is_empty() {
            return true;
        }
        ui.is_some_and(|ui| ui.confirm_conflicts(&conflicts))
    }

    /// Changes the function and `usages`, adding the edits to `transaction`.
    pub fn perform_refactoring(
        &self,
        db: &RoverDb,
        transaction: &mut PsiTransaction,
        usages: &[RsFunctionUsage],
    ) -> Result<(), PsiTransactionError> {
        let mut change_info = self.change_info.clone();
        let mut change_function = true;
        let mut pending = order_usages(usages);
        let mut inserted = InsertedRanges::default();
        loop {
            let mut round = Round::default();
            if change_function {
                change_function = false;
                let edit = edit_of(&change_info.config.function.syntax(db), |editor| {
                    self.usage_processor
                        .process_primary_method(db, editor, &change_info)
                });
                if let Some((file_id, edit)) = edit {
                    round.add(file_id, edit);
                }
            }

            let mut deferred = Vec::new();
            for usage in pending {
                let edit = edit_of(&usage.element.psi().syntax(db), |editor| {
                    self.usage_processor.process_usage(
                        db,
                        editor,
                        &change_info,
                        &usage,
                        false,
                        usages,
                    )
                });
                if let Some((file_id, edit)) = edit
                    && !round.add(file_id, edit)
                {
                    deferred.push(usage);
                }
            }

            if deferred.is_empty() {
                for (file_id, edit) in round.edits {
                    inserted.add(file_id, &edit);
                    transaction.add_file_edit(file_id, edit)?;
                }
                return inserted.reformat(db, transaction);
            }

            let function = TrackedRange::of(&change_info.config.function);
            let deferred: Vec<_> = deferred
                .into_iter()
                .map(|usage| {
                    let range = TrackedRange::of(&usage.element);
                    (usage, range)
                })
                .collect();
            for (file_id, edit) in &round.edits {
                inserted.add(*file_id, edit);
                transaction.add_file_edit(*file_id, edit.clone())?;
            }
            transaction.commit_to_db(db)?;

            let function = function
                .and_then(|range| range.relocate(db, &round.edits))
                .and_then(RsFunction::cast)
                .map(PsiNode::new);
            if let Some(function) = function {
                change_info.config.function = function;
            }
            pending = deferred
                .into_iter()
                .filter_map(|(usage, range)| {
                    let node = range?.relocate(db, &round.edits)?;
                    relocated_usage(&usage, node)
                })
                .collect();
        }
    }

    /// Finds the usages, checks for conflicts and performs the refactoring.
    pub fn run(
        &self,
        db: &RoverDb,
        transaction: &mut PsiTransaction,
        ui: Option<&mut dyn RefactoringUi>,
    ) -> Result<(), PsiTransactionError> {
        let usages = self.find_usages(db);
        if !self.preprocess_usages(db, &usages, ui) {
            return Ok(());
        }
        self.perform_refactoring(db, transaction, &usages)
    }
}

pub fn run_change_signature_refactoring(
    db: &RoverDb,
    transaction: &mut PsiTransaction,
    ui: Option<&mut dyn RefactoringUi>,
    config: RsChangeFunctionSignatureConfig,
) -> Result<(), PsiTransactionError> {
    RsChangeSignatureProcessor::new(config.create_change_info(true)).run(db, transaction, ui)
}

/// The edit of the file of `node` made by `process`, `None` if `process` makes none or the
/// edit is invalid.
fn edit_of(
    node: &SyntaxNode,
    process: impl FnOnce(&mut SyntaxEditor) -> bool,
) -> Option<(FileId, TextEdit)> {
    let mut editor = SyntaxEditor::new(node.clone());
    let file_id = editor.root().file_id()?;
    if !process(&mut editor) {
        return None;
    }
    match editor.finish() {
        Ok(edit) => Some((file_id, edit.text_edit)),
        Err(error) => {
            tracing::error!("invalid change signature edit: {error}");
            None
        }
    }
}

/// The usages in the order they are processed: implementations of the changed method first,
/// then the others from the innermost to the outermost, so that the edit of a call sees the
/// edits of the calls in its arguments.
fn order_usages(usages: &[RsFunctionUsage]) -> Vec<RsFunctionUsage> {
    let mut ordered = usages.to_vec();
    ordered.sort_by_key(|usage| {
        let is_implementation =
            matches!(usage.kind, RsFunctionUsageKind::MethodImplementation { .. });
        (!is_implementation, usage.element.text_range().len())
    });
    ordered
}

/// The non-overlapping edits of one pass over the usages.
#[derive(Default)]
struct Round {
    edits: IndexMap<FileId, TextEdit, FxBuildHasher>,
}

impl Round {
    /// Adds `edit` unless it overlaps the edits added before.
    fn add(&mut self, file_id: FileId, edit: TextEdit) -> bool {
        let merged = match self.edits.get(&file_id) {
            Some(existing) => existing.clone().union(edit),
            None => Ok(edit),
        };
        match merged {
            Ok(merged) => {
                self.edits.insert(file_id, merged);
                true
            }
            Err(_) => false,
        }
    }
}

/// The text inserted by the edits of the refactoring, reformatted once all edits are made,
/// like IntelliJ's postponed formatting of generated PSI.
#[derive(Default)]
struct InsertedRanges {
    ranges: IndexMap<FileId, Vec<TextRange>, FxBuildHasher>,
}

impl InsertedRanges {
    /// Records the text inserted by `edit`, moving the ranges recorded before through it.
    fn add(&mut self, file_id: FileId, edit: &TextEdit) {
        let ranges = self.ranges.entry(file_id).or_default();
        ranges.retain_mut(|range| {
            let mapped = map_offset(edit, range.start())
                .zip(map_offset(edit, range.end()))
                .and_then(|(start, end)| TextRange::try_new(start, end));
            match mapped {
                Some(mapped) => {
                    *range = mapped;
                    true
                }
                None => false,
            }
        });
        ranges.extend(inserted_ranges(edit));
    }

    /// Commits the edits of `transaction` and adds the edits reformatting the inserted text.
    fn reformat(
        self,
        db: &RoverDb,
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        if self.ranges.values().all(Vec::is_empty) {
            return Ok(());
        }
        transaction.commit_to_db(db)?;
        for (file_id, ranges) in &self.ranges {
            let Some(edit) = reformat_edit(db, *file_id, ranges) else {
                continue;
            };
            let Some(root) = db.rust_syntax(*file_id) else {
                continue;
            };
            let indels = edit
                .into_indels()
                .into_iter()
                .filter(|indel| is_reformatted_whitespace(&root, ranges, indel))
                .collect();
            if let Ok(edit) = TextEdit::from_indels(indels) {
                transaction.add_file_edit(*file_id, edit)?;
            }
        }
        Ok(())
    }
}

/// Whether the whitespace changed by `indel` is formatted after inserting `ranges`. IntelliJ
/// reformats the whitespace around the inserted elements, but not the whitespace inside of the
/// elements moved from elsewhere, e.g. between the name and the colon of a parameter.
fn is_reformatted_whitespace(root: &SyntaxNode, ranges: &[TextRange], indel: &Indel) -> bool {
    let gap = indel.delete;
    let Some(parent) = whitespace_parent(root, gap) else {
        return true;
    };
    ranges.iter().any(|&range| {
        if !range.intersects(gap) {
            return false;
        }
        if gap.start() <= range.start() || range.end() <= gap.end() {
            return true;
        }
        let covering = root.covering_element(range);
        let container = match covering {
            SyntaxElement::Node(node) => Some(node),
            SyntaxElement::Token(token) => token.parent(),
        };
        container == Some(parent.clone())
    })
}

/// The node `gap`, a range of whitespace or an empty range between two tokens, belongs to.
fn whitespace_parent(root: &SyntaxNode, gap: TextRange) -> Option<SyntaxNode> {
    if !gap.is_empty() {
        return match root.covering_element(gap) {
            SyntaxElement::Node(node) => Some(node),
            SyntaxElement::Token(token) => token.parent(),
        };
    }
    match root.token_at_offset(gap.start()) {
        TokenAtOffset::Between(left, right) => left
            .parent()?
            .ancestors()
            .find(|node| node.text_range().contains_range(right.text_range())),
        TokenAtOffset::Single(token) => token.parent(),
        TokenAtOffset::None => None,
    }
}

/// The usage of the same kind as `usage` at `node`, the node of its element in the edited tree.
fn relocated_usage(usage: &RsFunctionUsage, node: SyntaxNode) -> Option<RsFunctionUsage> {
    Some(match usage.kind {
        RsFunctionUsageKind::FunctionCall { .. } => {
            RsFunctionUsage::function_call(PsiNode::new(RsCallExpr::cast(node)?))
        }
        RsFunctionUsageKind::MethodCall { .. } => {
            RsFunctionUsage::method_call(PsiNode::new(RsMethodCall::cast(node)?))
        }
        RsFunctionUsageKind::Reference { .. } => {
            RsFunctionUsage::reference(PsiNode::new(RsPath::cast(node)?))
        }
        RsFunctionUsageKind::MethodImplementation { .. } => {
            RsFunctionUsage::method_implementation(PsiNode::new(RsFunction::cast(node)?))
        }
    })
}

/// The position of an element of a file, kept up to date across the edits committed while
/// changing the usages.
struct TrackedRange {
    file_id: FileId,
    range: TextRange,
    kind: RawSyntaxKind,
}

impl TrackedRange {
    fn of(element: &impl PsiElement) -> Option<TrackedRange> {
        Some(TrackedRange {
            file_id: element.psi().file_id()?,
            range: element.text_range(),
            kind: element.raw_kind(),
        })
    }

    /// The node at the position of the element after `edits` of the files, committed to `db`.
    fn relocate(
        self,
        db: &RoverDb,
        edits: &IndexMap<FileId, TextEdit, FxBuildHasher>,
    ) -> Option<SyntaxNode> {
        let range = match edits.get(&self.file_id) {
            Some(edit) => TextRange::try_new(
                map_offset(edit, self.range.start())?,
                map_offset(edit, self.range.end())?,
            )?,
            None => self.range,
        };
        let root = db.rust_syntax(self.file_id)?;
        let token = root.token_at_offset(range.start()).right_biased()?;
        token
            .parent_ancestors()
            .take_while(|node| node.text_range().start() == range.start())
            .find(|node| node.text_range() == range && node.kind() == self.kind)
    }
}

/// Maps `offset` through `edit`. Text inserted exactly at `offset` is placed after it. `None`
/// if the text around the offset is replaced.
fn map_offset(edit: &TextEdit, offset: TextSize) -> Option<TextSize> {
    let mut result = i64::from(u32::from(offset));
    for indel in edit {
        let (start, end) = (indel.delete.start(), indel.delete.end());
        if end <= offset && start < offset {
            result += i64::from(u32::from(TextSize::of(indel.insert.as_str())))
                - i64::from(u32::from(indel.delete.len()));
            continue;
        }
        if start < offset && offset < end {
            return None;
        }
        break;
    }
    u32::try_from(result).ok().map(TextSize::new)
}

#[cfg(test)]
mod tests {
    use rover_syntax::text_edit::Indel;

    use super::*;

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(TextSize::new(start), TextSize::new(end))
    }

    fn edit(indels: Vec<Indel>) -> TextEdit {
        TextEdit::from_indels(indels).unwrap()
    }

    #[test]
    fn maps_offsets_through_edit() {
        let edit = edit(vec![
            Indel::replace(range(2, 4), "xyz"),
            Indel::insert(TextSize::new(10), "ab"),
        ]);
        let map = |offset| map_offset(&edit, TextSize::new(offset));
        assert_eq!(map(1), Some(TextSize::new(1)));
        assert_eq!(map(2), Some(TextSize::new(2)));
        assert_eq!(map(3), None);
        assert_eq!(map(4), Some(TextSize::new(5)));
        assert_eq!(map(10), Some(TextSize::new(11)));
        assert_eq!(map(12), Some(TextSize::new(15)));
    }

    #[test]
    fn rejects_overlapping_edits_of_a_round() {
        let file_id = FileId(0);
        let mut round = Round::default();
        assert!(round.add(file_id, edit(vec![Indel::delete(range(2, 8))])));
        assert!(round.add(file_id, edit(vec![Indel::delete(range(8, 9))])));
        assert!(!round.add(file_id, edit(vec![Indel::replace(range(4, 5), "x")])));
        assert_eq!(round.edits[&file_id].iter().count(), 2);
    }
}
