use std::iter;
use std::mem;
use std::ops::RangeInclusive;

use rover_base::text::{TextRange, TextSize};
use rustc_hash::FxHashMap;

use crate::doc_syntax::RsDocCommentElementType;
use crate::green::{GreenElement, GreenNode, GreenToken};
use crate::red::{Direction, SyntaxElement, SyntaxNode, TreeOrigin};
use crate::text_edit::{Indel, TextEdit};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SyntaxEditorError {
    #[error("the root of the edited tree must be replaced by exactly one node")]
    InvalidRootReplacement,
    #[error("elements cannot be inserted next to the root of the edited tree")]
    InsertionNextToRoot,
    #[error("the bounds of a replaced range are not siblings in order: {0:?}")]
    InvalidRange(RangeInclusive<SyntaxElement>),
    #[error("cyclic replacement of {0:?}")]
    Cycle(SyntaxElement),
}

#[derive(Debug, Default)]
struct Changes {
    replacement: Option<Vec<SyntaxElement>>,
    before: Vec<SyntaxElement>,
    after: Vec<SyntaxElement>,
    first_children: Vec<SyntaxElement>,
    last_children: Vec<SyntaxElement>,
}

impl Changes {
    fn has_child_insertions(&self) -> bool {
        !self.first_children.is_empty() || !self.last_children.is_empty()
    }
}

/// Records structural edits against an immutable syntax tree and compiles them into a new tree
/// plus a single non-overlapping [`TextEdit`] of the original text.
///
/// Edits may target elements of the edited tree as well as elements of trees that are
/// inserted by other edits, which makes chained edits possible (replace a node, then insert
/// next to or inside its replacement). Edits inside an element that is itself replaced or
/// deleted are discarded. Elements of the edited tree that are inserted somewhere are copied
/// as they were in the original tree.
#[derive(Debug)]
pub struct SyntaxEditor {
    root: SyntaxNode,
    changes: FxHashMap<SyntaxElement, Changes>,
    errors: Vec<SyntaxEditorError>,
}

/// The result of [`SyntaxEditor::finish`].
#[derive(Debug, Clone)]
pub struct SyntaxEdit {
    pub old_root: SyntaxNode,
    pub new_root: SyntaxNode,
    pub text_edit: TextEdit,
}

impl SyntaxEditor {
    /// Starts editing the whole tree `node` belongs to.
    pub fn new(node: SyntaxNode) -> SyntaxEditor {
        SyntaxEditor {
            root: node.root(),
            changes: FxHashMap::default(),
            errors: Vec::new(),
        }
    }

    pub fn root(&self) -> &SyntaxNode {
        &self.root
    }

    fn changes(&mut self, element: SyntaxElement) -> &mut Changes {
        self.changes.entry(element).or_default()
    }

    pub fn replace(&mut self, old: impl Into<SyntaxElement>, new: impl Into<SyntaxElement>) {
        self.replace_with_many(old, vec![new.into()]);
    }

    pub fn replace_with_many(&mut self, old: impl Into<SyntaxElement>, new: Vec<SyntaxElement>) {
        self.changes(old.into()).replacement = Some(new);
    }

    /// Replaces the siblings from `range.start()` to `range.end()` inclusive with `new`.
    pub fn replace_all(&mut self, range: RangeInclusive<SyntaxElement>, new: Vec<SyntaxElement>) {
        let (first, last) = (range.start(), range.end());
        let siblings_in_order = first.parent() == last.parent()
            && first
                .siblings_with_tokens(Direction::Next)
                .any(|sibling| sibling == *last);
        if !siblings_in_order {
            self.errors.push(SyntaxEditorError::InvalidRange(range));
            return;
        }
        let rest: Vec<SyntaxElement> = if first == last {
            Vec::new()
        } else {
            first
                .siblings_with_tokens(Direction::Next)
                .skip(1)
                .take_while(|sibling| sibling != last)
                .chain(iter::once(last.clone()))
                .collect()
        };
        self.replace_with_many(first.clone(), new);
        for sibling in rest {
            self.delete(sibling);
        }
    }

    pub fn delete(&mut self, element: impl Into<SyntaxElement>) {
        self.replace_with_many(element, Vec::new());
    }

    pub fn delete_all(&mut self, range: RangeInclusive<SyntaxElement>) {
        self.replace_all(range, Vec::new());
    }

    pub fn insert_before(
        &mut self,
        anchor: impl Into<SyntaxElement>,
        new: impl Into<SyntaxElement>,
    ) {
        self.insert_all_before(anchor, vec![new.into()]);
    }

    pub fn insert_all_before(&mut self, anchor: impl Into<SyntaxElement>, new: Vec<SyntaxElement>) {
        self.changes(anchor.into()).before.extend(new);
    }

    pub fn insert_after(
        &mut self,
        anchor: impl Into<SyntaxElement>,
        new: impl Into<SyntaxElement>,
    ) {
        self.insert_all_after(anchor, vec![new.into()]);
    }

    pub fn insert_all_after(&mut self, anchor: impl Into<SyntaxElement>, new: Vec<SyntaxElement>) {
        self.changes(anchor.into()).after.extend(new);
    }

    /// Inserts `new` before all current children of `parent`.
    pub fn prepend_child(&mut self, parent: &SyntaxNode, new: impl Into<SyntaxElement>) {
        self.changes(parent.clone().into())
            .first_children
            .push(new.into());
    }

    /// Inserts `new` after all current children of `parent`, IntelliJ's `PsiElement.add`.
    pub fn append_child(&mut self, parent: &SyntaxNode, new: impl Into<SyntaxElement>) {
        self.changes(parent.clone().into())
            .last_children
            .push(new.into());
    }

    /// Builds the edited tree and the text edit turning the original text into its text.
    pub fn finish(self) -> Result<SyntaxEdit, SyntaxEditorError> {
        if let Some(error) = self.errors.first() {
            return Err(error.clone());
        }
        let root_element = SyntaxElement::from(self.root.clone());
        if let Some(changes) = self.changes.get(&root_element)
            && (!changes.before.is_empty() || !changes.after.is_empty())
        {
            return Err(SyntaxEditorError::InsertionNextToRoot);
        }
        let mut rewriter = Rewriter {
            editor: &self,
            pieces: Vec::new(),
            pending: String::new(),
            stack: Vec::new(),
        };
        let mut output = Vec::new();
        rewriter.emit_at_position(&root_element, true, &mut output)?;
        let new_root = match output.as_slice() {
            [GreenElement::Node(node)] => node.clone(),
            _ => return Err(SyntaxEditorError::InvalidRootReplacement),
        };
        let text_edit = rewriter.text_edit(self.root.text_range().end());
        Ok(SyntaxEdit {
            new_root: SyntaxNode::new_root(new_root, TreeOrigin::synthetic()),
            old_root: self.root,
            text_edit,
        })
    }

    /// The text edit of [`SyntaxEditor::finish`]. Invalid edits are logged and yield an empty
    /// edit.
    pub fn finish_text_edit(self) -> TextEdit {
        match self.finish() {
            Ok(edit) => edit.text_edit,
            Err(error) => {
                tracing::error!("invalid syntax edit: {error}");
                TextEdit::default()
            }
        }
    }
}

/// A part of the output text: either kept from the original text or newly inserted.
enum Piece {
    Original(TextRange),
    New(String),
}

struct Rewriter<'a> {
    editor: &'a SyntaxEditor,
    pieces: Vec<Piece>,
    pending: String,
    stack: Vec<SyntaxElement>,
}

impl Rewriter<'_> {
    /// Emits `element` at its position in the output: inserted siblings, its replacement or
    /// its (rewritten) content. `original` tells whether the position is the element's position
    /// in the edited tree.
    fn emit_at_position(
        &mut self,
        element: &SyntaxElement,
        original: bool,
        output: &mut Vec<GreenElement>,
    ) -> Result<(), SyntaxEditorError> {
        if self.stack.contains(element) {
            return Err(SyntaxEditorError::Cycle(element.clone()));
        }
        self.stack.push(element.clone());
        let changes = self.editor.changes.get(element);
        if let Some(changes) = changes {
            for new in &changes.before {
                self.emit_new(new, output)?;
            }
        }
        match changes.and_then(|changes| changes.replacement.as_ref()) {
            Some(replacement) => {
                for new in replacement {
                    self.emit_new(new, output)?;
                }
            }
            None => self.emit_content(element, original, output)?,
        }
        if let Some(changes) = changes {
            for new in &changes.after {
                self.emit_new(new, output)?;
            }
        }
        self.stack.pop();
        Ok(())
    }

    fn emit_new(
        &mut self,
        new: &SyntaxElement,
        output: &mut Vec<GreenElement>,
    ) -> Result<(), SyntaxEditorError> {
        if new.is_in_same_tree(&self.editor.root) {
            let green = new.green();
            green.write_text(&mut self.pending);
            output.push(green);
            return Ok(());
        }
        self.emit_at_position(new, false, output)
    }

    fn emit_content(
        &mut self,
        element: &SyntaxElement,
        original: bool,
        output: &mut Vec<GreenElement>,
    ) -> Result<(), SyntaxEditorError> {
        if let SyntaxElement::Token(token) = element
            && let Some(contents) = RsDocCommentElementType::contents(token)
            && self.has_changes_inside(&contents)
        {
            let mut rebuilt = Vec::new();
            self.emit_content(&contents.into(), original, &mut rebuilt)?;
            let mut text = String::new();
            for green in &rebuilt {
                green.write_text(&mut text);
            }
            output.push(GreenToken::new(token.kind(), text).into());
            return Ok(());
        }
        let node = match element {
            SyntaxElement::Node(node) if self.has_changes_inside(node) => node,
            _ => {
                let green = element.green();
                if original {
                    self.push_original(element.text_range());
                } else {
                    green.write_text(&mut self.pending);
                }
                output.push(green);
                return Ok(());
            }
        };
        let changes = self.editor.changes.get(element);
        let mut children = Vec::new();
        if let Some(changes) = changes {
            for new in &changes.first_children {
                self.emit_new(new, &mut children)?;
            }
        }
        for child in node.children_with_tokens() {
            self.emit_at_position(&child, original, &mut children)?;
        }
        if let Some(changes) = changes {
            for new in &changes.last_children {
                self.emit_new(new, &mut children)?;
            }
        }
        let rebuilt = match node.error_message() {
            Some(message) => GreenNode::new_error(node.kind(), message, children),
            None => GreenNode::new(node.kind(), children),
        };
        output.push(rebuilt.into());
        Ok(())
    }

    fn has_changes_inside(&self, node: &SyntaxNode) -> bool {
        let range = node.text_range();
        self.editor.changes.iter().any(|(target, changes)| {
            if target.as_node() == Some(node) {
                return changes.has_child_insertions();
            }
            target.is_in_same_tree(node) && range.contains_range(target.text_range())
        })
    }

    fn push_original(&mut self, range: TextRange) {
        let pending = mem::take(&mut self.pending);
        self.pieces.push(Piece::New(pending));
        self.pieces.push(Piece::Original(range));
    }

    fn text_edit(mut self, old_len: TextSize) -> TextEdit {
        let pending = mem::take(&mut self.pending);
        self.pieces.push(Piece::New(pending));
        let mut indels = Vec::new();
        let mut cursor = TextSize::ZERO;
        let mut inserted = String::new();
        for piece in self.pieces {
            match piece {
                Piece::New(text) => inserted.push_str(&text),
                Piece::Original(range) => {
                    if range.start() != cursor || !inserted.is_empty() {
                        let deleted = TextRange::new(cursor, range.start().max(cursor));
                        indels.push(Indel::replace(deleted, mem::take(&mut inserted)));
                    }
                    cursor = cursor.max(range.end());
                }
            }
        }
        if cursor != old_len || !inserted.is_empty() {
            indels.push(Indel::replace(
                TextRange::new(cursor, old_len.max(cursor)),
                inserted,
            ));
        }
        TextEdit::from_indels(indels).unwrap_or_else(|error| {
            tracing::error!("syntax editor produced overlapping edits: {error}");
            TextEdit::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::green::tests::{COMMA, IDENT, ITEM, LIST, ROOT, WHITESPACE, sample_tree};
    use crate::green::{GreenNodeBuilder, GreenToken};

    fn tree() -> SyntaxNode {
        SyntaxNode::new_root(
            sample_tree(),
            TreeOrigin::Physical(rover_base::ids::FileId(1)),
        )
    }

    /// A detached `ITEM(identifier)` as a PSI factory would create it.
    fn new_item(text: &str) -> SyntaxNode {
        SyntaxNode::new_detached(GreenNode::new(ITEM, [GreenToken::new(IDENT, text).into()]))
    }

    fn new_token(kind: crate::green::RawSyntaxKind, text: &str) -> SyntaxElement {
        let mut builder = GreenNodeBuilder::new();
        builder.start_node(ROOT);
        builder.token(kind, text);
        builder.finish_node();
        SyntaxNode::new_detached(builder.finish().unwrap())
            .first_child_or_token()
            .unwrap()
    }

    fn items(root: &SyntaxNode) -> Vec<SyntaxNode> {
        root.descendants()
            .filter(|node| node.kind() == ITEM)
            .collect()
    }

    fn check(editor: SyntaxEditor, expected: &str) -> SyntaxEdit {
        let old_text = editor.root().text();
        let edit = editor.finish().unwrap();
        assert_eq!(edit.new_root.text(), expected);
        assert_eq!(edit.text_edit.apply(&old_text), expected);
        edit
    }

    #[test]
    fn no_changes_produce_empty_edit() {
        let root = tree();
        let edit = check(SyntaxEditor::new(root.clone()), "a, b c");
        assert!(edit.text_edit.is_empty());
        assert_eq!(edit.new_root.green(), root.green());
    }

    #[test]
    fn replace_and_delete() {
        let root = tree();
        let [a, b] = items(&root).try_into().unwrap();
        let mut editor = SyntaxEditor::new(a.clone());
        editor.replace(a, new_item("first"));
        editor.delete(root.last_token().unwrap());
        let edit = check(editor, "first, b ");
        assert_eq!(edit.text_edit.len(), 2);
        let new_items = items(&edit.new_root);
        assert_eq!(new_items[0].text(), "first");
        assert_eq!(new_items[1].text(), b.text());
        assert_eq!(new_items[1].green(), b.green());
    }

    #[test]
    fn inserts_keep_call_order() {
        let root = tree();
        let [a, b] = items(&root).try_into().unwrap();
        let mut editor = SyntaxEditor::new(root.clone());
        editor.insert_after(a.clone(), new_token(WHITESPACE, " "));
        editor.insert_after(a.clone(), new_item("x"));
        editor.insert_before(b.clone(), new_item("y"));
        editor.insert_all_before(b, vec![new_token(COMMA, ","), new_token(WHITESPACE, " ")]);
        editor.prepend_child(&root, new_item("start"));
        editor.append_child(&root, new_item("end"));
        let edit = check(editor, "starta x, y, b cend");
        assert_eq!(edit.new_root.first_child().unwrap().kind(), ITEM);
    }

    #[test]
    fn chained_edits_on_replacement() {
        let root = tree();
        let [a, _] = items(&root).try_into().unwrap();
        let replacement = new_item("new");
        let mut editor = SyntaxEditor::new(root);
        editor.replace(a, replacement.clone());
        editor.insert_after(replacement.clone(), new_token(COMMA, ";"));
        let inner = replacement.first_token().unwrap();
        editor.replace(inner, new_token(IDENT, "renamed"));
        let newer = new_item("newer");
        editor.insert_before(replacement, newer.clone());
        editor.append_child(&newer, new_token(IDENT, "!"));
        check(editor, "newer!renamed;, b c");
    }

    #[test]
    fn nested_replacement_wins_over_inner_edits() {
        let root = tree();
        let [a, b] = items(&root).try_into().unwrap();
        let list = root.first_child().unwrap();
        let mut editor = SyntaxEditor::new(root.clone());
        editor.replace(a, new_item("ignored"));
        editor.delete(b);
        editor.replace(list, new_item("list"));
        let edit = check(editor, "list c");
        assert_eq!(edit.text_edit.len(), 1);
        assert_eq!(
            edit.text_edit.iter().next().unwrap().delete,
            TextRange::new(TextSize::new(0), TextSize::new(4))
        );
    }

    #[test]
    fn replace_all_and_moves() {
        let root = tree();
        let [a, b] = items(&root).try_into().unwrap();
        let list = root.first_child().unwrap();
        let mut editor = SyntaxEditor::new(root.clone());
        let comma = a.next_sibling_or_token().unwrap();
        editor.replace_all(
            SyntaxElement::from(a.clone())..=comma,
            vec![new_item("z").into()],
        );
        editor.insert_after(root.last_token().unwrap(), a.clone());
        check(editor, "z b ca");

        let mut editor = SyntaxEditor::new(root.clone());
        editor.delete_all(SyntaxElement::from(b.clone())..=SyntaxElement::from(a.clone()));
        assert!(matches!(
            editor.finish(),
            Err(SyntaxEditorError::InvalidRange(_))
        ));

        let mut editor = SyntaxEditor::new(root.clone());
        editor.delete_all(SyntaxElement::from(a)..=SyntaxElement::from(b));
        editor.append_child(&list, new_item("only"));
        check(editor, "only c");

        let mut editor = SyntaxEditor::new(root.clone());
        let [a, _] = items(&root).try_into().unwrap();
        editor.delete_all(SyntaxElement::from(a.clone())..=SyntaxElement::from(a));
        check(editor, ", b c");
    }

    #[test]
    fn root_edits() {
        let root = tree();
        let mut editor = SyntaxEditor::new(root.clone());
        editor.replace(
            root.clone(),
            SyntaxNode::new_detached(GreenNode::new(ROOT, [])),
        );
        let edit = check(editor, "");
        assert_eq!(edit.new_root.kind(), ROOT);

        let mut editor = SyntaxEditor::new(root.clone());
        editor.delete(root.clone());
        assert_eq!(
            editor.finish().unwrap_err(),
            SyntaxEditorError::InvalidRootReplacement
        );

        let mut editor = SyntaxEditor::new(root.clone());
        editor.insert_before(root.clone(), new_item("x"));
        assert_eq!(
            editor.finish().unwrap_err(),
            SyntaxEditorError::InsertionNextToRoot
        );
        let mut editor = SyntaxEditor::new(root);
        editor.append_child(&new_item("y"), new_item("unused"));
        assert!(editor.finish_text_edit().is_empty());
    }

    #[test]
    fn cyclic_replacements_are_rejected() {
        let root = tree();
        let [a, _] = items(&root).try_into().unwrap();
        let first = new_item("first");
        let second = new_item("second");
        let mut editor = SyntaxEditor::new(root);
        editor.replace(a, first.clone());
        editor.replace(first.clone(), second.clone());
        editor.replace(second, first);
        assert!(matches!(editor.finish(), Err(SyntaxEditorError::Cycle(_))));
    }

    #[test]
    fn edits_inside_lists_rebuild_only_touched_nodes() {
        let root = tree();
        let [_, b] = items(&root).try_into().unwrap();
        let mut editor = SyntaxEditor::new(root.clone());
        editor.replace(b.first_token().unwrap(), new_token(IDENT, "bee"));
        let edit = check(editor, "a, bee c");
        let old_first = items(&root)[0].green().clone();
        assert!(items(&edit.new_root)[0].green().ptr_eq(&old_first));
        assert_eq!(edit.new_root.first_child().unwrap().kind(), LIST);
        assert_eq!(
            edit.text_edit.into_indels(),
            [Indel::replace(
                TextRange::new(TextSize::new(3), TextSize::new(4)),
                "bee"
            )]
        );
    }
}
