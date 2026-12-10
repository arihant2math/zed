use std::sync::Arc;

use indexmap::IndexMap;
use rover_base::ids::FileId;
use rover_base::text::{LineIndex, TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_syntax::syntax_editor::{SyntaxEditor, SyntaxEditorError};
use rover_syntax::text_edit::{Indel, TextEdit, TextEditError};
use rustc_hash::FxBuildHasher;

use crate::db::{AppliedChange, Change, ChangeError, RoverDb};

/// The minimal single-hunk edit turning `old` into `new`.
pub fn text_diff(old: &str, new: &str) -> TextEdit {
    let prefix = old
        .char_indices()
        .zip(new.chars())
        .find(|((_, a), b)| a != b)
        .map_or(old.len().min(new.len()), |((index, _), _)| index);
    let max_suffix = old.len().min(new.len()) - prefix;
    let suffix = old[prefix..]
        .chars()
        .rev()
        .zip(new[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .scan(0, |len, char_len| {
            *len += char_len;
            Some(*len)
        })
        .take_while(|len| *len <= max_suffix)
        .last()
        .unwrap_or(0);
    let deleted = TextRange::new(offset(prefix), offset(old.len() - suffix));
    let inserted = &new[prefix..new.len() - suffix];
    if deleted.is_empty() && inserted.is_empty() {
        return TextEdit::default();
    }
    TextEdit::replace(deleted, inserted)
}

fn offset(offset: usize) -> TextSize {
    TextSize::try_from(offset).expect("text is longer than u32::MAX bytes")
}

enum Segment<'a> {
    /// A range of the original text.
    Copy(TextRange),
    Insert(&'a str),
}

impl Segment<'_> {
    fn len(&self) -> TextSize {
        match self {
            Segment::Copy(range) => range.len(),
            Segment::Insert(text) => TextSize::of(text),
        }
    }
}

/// Composes `first`, an edit of a text of `original_len`, with `second`, an edit of the
/// result of `first`, into one edit of the original text.
pub fn compose_text_edits(original_len: TextSize, first: &TextEdit, second: &TextEdit) -> TextEdit {
    let mut segments = Vec::with_capacity(2 * first.len() + 1);
    let mut copied = TextSize::ZERO;
    for indel in first {
        segments.push(Segment::Copy(TextRange::new(copied, indel.delete.start())));
        segments.push(Segment::Insert(&indel.insert));
        copied = indel.delete.end();
    }
    segments.push(Segment::Copy(TextRange::new(copied, original_len)));
    segments.retain(|segment| segment.len() != TextSize::ZERO);

    let mut result: Vec<Segment<'_>> = Vec::with_capacity(segments.len() + 2 * second.len());
    let mut indels = second.iter().peekable();
    let mut position = TextSize::ZERO;
    for segment in segments {
        let len = segment.len();
        let mut cursor = TextSize::ZERO;
        while cursor < len {
            let absolute = position + cursor;
            match indels.peek() {
                Some(indel) if indel.delete.start() <= absolute => {
                    if indel.delete.end() <= absolute {
                        result.push(Segment::Insert(&indel.insert));
                        indels.next();
                    } else {
                        cursor = (indel.delete.end() - position).min(len);
                    }
                }
                next => {
                    let end = next.map_or(len, |indel| (indel.delete.start() - position).min(len));
                    result.push(match segment {
                        Segment::Copy(range) => Segment::Copy(TextRange::new(
                            range.start() + cursor,
                            range.start() + end,
                        )),
                        Segment::Insert(text) => {
                            Segment::Insert(&text[usize::from(cursor)..usize::from(end)])
                        }
                    });
                    cursor = end;
                }
            }
        }
        position += len;
    }
    for indel in indels {
        result.push(Segment::Insert(&indel.insert));
    }

    let mut composed = Vec::new();
    let mut original_position = TextSize::ZERO;
    let mut pending = String::new();
    for segment in result {
        match segment {
            Segment::Insert(text) => pending.push_str(text),
            Segment::Copy(range) if range.is_empty() => {}
            Segment::Copy(range) => {
                if range.start() != original_position || !pending.is_empty() {
                    composed.push(Indel::replace(
                        TextRange::new(original_position, range.start()),
                        std::mem::take(&mut pending),
                    ));
                }
                original_position = range.end();
            }
        }
    }
    if original_position != original_len || !pending.is_empty() {
        composed.push(Indel::replace(
            TextRange::new(original_position, original_len),
            pending,
        ));
    }
    TextEdit::from_indels(composed).expect("invariant: composed indels are ordered and disjoint")
}

/// An editable copy of a file's text, IntelliJ's `Document`. Edits accumulate into
/// [`Document::pending_edit`] until the document is committed with
/// [`RoverDb::commit_document`].
#[derive(Debug, Clone)]
pub struct Document {
    file_id: FileId,
    text: String,
    loaded_len: TextSize,
    pending_edit: TextEdit,
    modification_stamp: u64,
    line_index: Option<Arc<LineIndex>>,
}

impl Document {
    pub fn new(file_id: FileId, text: impl Into<String>) -> Document {
        let text = text.into();
        Document {
            file_id,
            loaded_len: TextSize::of(&text),
            text,
            pending_edit: TextEdit::default(),
            modification_stamp: 0,
            line_index: None,
        }
    }

    pub fn file_id(&self) -> FileId {
        self.file_id
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn len(&self) -> TextSize {
        TextSize::of(&self.text)
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn modification_stamp(&self) -> u64 {
        self.modification_stamp
    }

    pub fn is_modified(&self) -> bool {
        !self.pending_edit.is_empty()
    }

    /// All modifications since the document was loaded, as one edit of the loaded text.
    pub fn pending_edit(&self) -> &TextEdit {
        &self.pending_edit
    }

    pub fn line_index(&mut self) -> Arc<LineIndex> {
        self.line_index
            .get_or_insert_with(|| Arc::new(LineIndex::new(&self.text)))
            .clone()
    }

    pub fn line_count(&mut self) -> u32 {
        self.line_index().line_count()
    }

    /// The zero-based line containing `offset`.
    pub fn line_number(&mut self, offset: TextSize) -> Option<u32> {
        self.line_index().line_col(offset).map(|it| it.line)
    }

    pub fn line_start_offset(&mut self, line: u32) -> Option<TextSize> {
        self.line_index().line_range(line).map(|it| it.start())
    }

    /// The end of `line`, excluding its line break.
    pub fn line_end_offset(&mut self, line: u32) -> Option<TextSize> {
        let range = self.line_index().line_range(line)?;
        let has_newline = self.text[range].ends_with('\n');
        Some(range.end() - TextSize::new(u32::from(has_newline)))
    }

    pub fn insert_string(&mut self, offset: TextSize, text: &str) -> Result<(), TextEditError> {
        self.apply_edit(&TextEdit::insert(offset, text))
    }

    pub fn delete_string(&mut self, range: TextRange) -> Result<(), TextEditError> {
        self.apply_edit(&TextEdit::delete(range))
    }

    pub fn replace_string(&mut self, range: TextRange, text: &str) -> Result<(), TextEditError> {
        self.apply_edit(&TextEdit::replace(range, text))
    }

    pub fn set_text(&mut self, text: &str) {
        let edit = text_diff(&self.text, text);
        self.apply_edit(&edit)
            .expect("invariant: a diff of the current text applies to it");
    }

    /// Applies an edit of the current text.
    pub fn apply_edit(&mut self, edit: &TextEdit) -> Result<(), TextEditError> {
        if edit.is_empty() {
            return Ok(());
        }
        self.text = edit.try_apply(&self.text)?;
        self.pending_edit = compose_text_edits(self.loaded_len, &self.pending_edit, edit);
        self.modification_stamp += 1;
        self.line_index = None;
        Ok(())
    }
}

/// A file system operation of a [`WorkspaceEdit`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileSystemEdit {
    Create { path: VfsPath, text: String },
    Move { from: VfsPath, to: VfsPath },
    Delete { path: VfsPath },
}

/// Text edits of several files plus file system operations, applied text edits first. The
/// result of refactorings and quick fixes, returned to the editor as an LSP `WorkspaceEdit`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspaceEdit {
    pub text_edits: IndexMap<FileId, TextEdit, FxBuildHasher>,
    pub file_system_edits: Vec<FileSystemEdit>,
}

impl WorkspaceEdit {
    pub fn new() -> WorkspaceEdit {
        WorkspaceEdit::default()
    }

    pub fn is_empty(&self) -> bool {
        self.text_edits.values().all(TextEdit::is_empty) && self.file_system_edits.is_empty()
    }

    pub fn text_edit(&self, file_id: FileId) -> Option<&TextEdit> {
        self.text_edits.get(&file_id)
    }

    /// Adds an edit of the same text the other edits of `file_id` apply to.
    pub fn add_text_edit(&mut self, file_id: FileId, edit: TextEdit) -> Result<(), TextEditError> {
        if edit.is_empty() {
            return Ok(());
        }
        let merged = match self.text_edits.get(&file_id) {
            Some(existing) => existing.clone().union(edit)?,
            None => edit,
        };
        self.text_edits.insert(file_id, merged);
        Ok(())
    }

    pub fn add_file_system_edit(&mut self, edit: FileSystemEdit) {
        self.file_system_edits.push(edit);
    }

    pub fn merge(&mut self, other: WorkspaceEdit) -> Result<(), TextEditError> {
        for (file_id, edit) in other.text_edits {
            self.add_text_edit(file_id, edit)?;
        }
        self.file_system_edits.extend(other.file_system_edits);
        Ok(())
    }

    /// The database change performing this edit.
    pub fn to_change(&self, db: &RoverDb) -> Result<Change, ChangeError> {
        let mut change = Change::new();
        for (&file_id, edit) in &self.text_edits {
            if !edit.is_empty() {
                change.edit_file(file_id, edit.clone());
            }
        }
        for edit in &self.file_system_edits {
            match edit {
                FileSystemEdit::Create { path, text } => {
                    change.set_file_text(path.clone(), text.as_str());
                }
                FileSystemEdit::Move { from, to } => {
                    let file_id = db
                        .vfs()
                        .file_id(from)
                        .ok_or_else(|| ChangeError::UnknownPath(from.clone()))?;
                    if db.vfs().is_directory(file_id) {
                        self.move_directory(db, file_id, to, &mut change)?;
                        change.delete_file(from.clone());
                    } else {
                        change.delete_file(from.clone());
                        self.move_file(db, file_id, to, &mut change)?;
                    }
                }
                FileSystemEdit::Delete { path } => {
                    change.delete_file(path.clone());
                }
            }
        }
        Ok(change)
    }

    /// Writes the text of `file_id` with the edits of this edit applied to `to`.
    fn move_file(
        &self,
        db: &RoverDb,
        file_id: FileId,
        to: &VfsPath,
        change: &mut Change,
    ) -> Result<(), ChangeError> {
        let text = db
            .file_text(file_id)
            .ok_or(ChangeError::UnknownFile(file_id))?;
        let text = match self.text_edits.get(&file_id) {
            Some(edit) => edit
                .try_apply(&text)
                .map_err(|source| ChangeError::InvalidEdit { file_id, source })?
                .into(),
            None => text,
        };
        change.set_file_text(to.clone(), text);
        Ok(())
    }

    /// Recreates the directory `directory` and its contents at `to`.
    fn move_directory(
        &self,
        db: &RoverDb,
        directory: FileId,
        to: &VfsPath,
        change: &mut Change,
    ) -> Result<(), ChangeError> {
        change.create_directory(to.clone());
        let vfs = db.vfs();
        for child in vfs.children(directory) {
            let name = vfs.path(child).ok_or(ChangeError::UnknownFile(child))?;
            let target = to.join(name.name());
            if vfs.is_directory(child) {
                self.move_directory(db, child, &target, change)?;
            } else {
                self.move_file(db, child, &target, change)?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PsiTransactionError {
    #[error(transparent)]
    Edit(#[from] TextEditError),
    #[error(transparent)]
    Syntax(#[from] SyntaxEditorError),
    #[error("the edited tree does not belong to a file")]
    DetachedTree,
    #[error(transparent)]
    Change(#[from] ChangeError),
}

#[derive(Debug, Clone)]
struct CommittedEdit {
    original_len: TextSize,
    edit: TextEdit,
}

/// Accumulates the edits of a multi-step modification, the replacement of a
/// `WriteCommandAction`. Steps that need the semantics of the modified code commit the pending
/// edits to the database with [`PsiTransaction::commit_to_db`]; the edit of the whole
/// transaction relative to the original texts is [`PsiTransaction::into_workspace_edit`].
#[derive(Debug, Default)]
pub struct PsiTransaction {
    pending: WorkspaceEdit,
    committed: IndexMap<FileId, CommittedEdit, FxBuildHasher>,
    committed_file_system_edits: Vec<FileSystemEdit>,
}

impl PsiTransaction {
    pub fn new() -> PsiTransaction {
        PsiTransaction::default()
    }

    pub fn has_pending_edits(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Adds an edit of the current (committed) text of `file_id`.
    pub fn add_file_edit(&mut self, file_id: FileId, edit: TextEdit) -> Result<(), TextEditError> {
        self.pending.add_text_edit(file_id, edit)
    }

    /// Adds the edit built by `editor`, whose tree must be the current tree of a file.
    pub fn add_syntax_edit(&mut self, editor: SyntaxEditor) -> Result<FileId, PsiTransactionError> {
        let file_id = editor
            .root()
            .file_id()
            .ok_or(PsiTransactionError::DetachedTree)?;
        let edit = editor.finish()?;
        self.pending.add_text_edit(file_id, edit.text_edit)?;
        Ok(file_id)
    }

    pub fn add_file_system_edit(&mut self, edit: FileSystemEdit) {
        self.pending.add_file_system_edit(edit);
    }

    /// Where the uncommitted file system edits move `path`, directly or with a moved ancestor
    /// directory; `None` if they do not move it.
    pub fn pending_move_target(&self, path: &VfsPath) -> Option<VfsPath> {
        let mut current = path.clone();
        let mut moved = false;
        for edit in &self.pending.file_system_edits {
            let FileSystemEdit::Move { from, to } = edit else {
                continue;
            };
            if current == *from {
                current = to.clone();
            } else if let Some(relative) = current.relative_to(from) {
                current = to.join(&relative);
            } else {
                continue;
            }
            moved = true;
        }
        moved.then_some(current)
    }

    /// The uncommitted edit of `file_id`, relative to its current (committed) text.
    pub fn pending_text_edit(&self, file_id: FileId) -> Option<&TextEdit> {
        self.pending.text_edit(file_id)
    }

    /// The edit of `file_id` made by the whole transaction, committed or not, relative to its
    /// text before the transaction.
    pub fn text_edit(&self, file_id: FileId) -> Option<TextEdit> {
        let pending = self.pending.text_edit(file_id);
        match (self.committed.get(&file_id), pending) {
            (Some(committed), Some(pending)) => Some(compose_text_edits(
                committed.original_len,
                &committed.edit,
                pending,
            )),
            (Some(committed), None) => Some(committed.edit.clone()),
            (None, pending) => pending.cloned(),
        }
    }

    /// Applies the pending edits to `db` atomically.
    pub fn commit_to_db(&mut self, db: &RoverDb) -> Result<AppliedChange, PsiTransactionError> {
        let change = self.pending.to_change(db)?;
        let lens: Vec<(FileId, TextSize)> = self
            .pending
            .text_edits
            .keys()
            .filter(|file_id| !self.committed.contains_key(*file_id))
            .map(|&file_id| {
                let len = db
                    .file_text(file_id)
                    .map_or(TextSize::ZERO, |text| TextSize::of(&text));
                (file_id, len)
            })
            .collect();
        let applied = db.apply_change(change)?;
        for (file_id, original_len) in lens {
            self.committed.insert(
                file_id,
                CommittedEdit {
                    original_len,
                    edit: TextEdit::default(),
                },
            );
        }
        let pending = std::mem::take(&mut self.pending);
        for (file_id, edit) in pending.text_edits {
            let committed = &mut self.committed[&file_id];
            committed.edit = compose_text_edits(committed.original_len, &committed.edit, &edit);
        }
        self.committed_file_system_edits
            .extend(pending.file_system_edits);
        Ok(applied)
    }

    /// All edits of the transaction, committed or not, relative to the texts before it.
    pub fn into_workspace_edit(self) -> WorkspaceEdit {
        let mut result = WorkspaceEdit::new();
        let mut pending = self.pending;
        for (file_id, committed) in self.committed {
            let edit = match pending.text_edits.swap_remove(&file_id) {
                Some(edit) => compose_text_edits(committed.original_len, &committed.edit, &edit),
                None => committed.edit,
            };
            if !edit.is_empty() {
                result.text_edits.insert(file_id, edit);
            }
        }
        result.text_edits.extend(pending.text_edits);
        result.file_system_edits = self.committed_file_system_edits;
        result.file_system_edits.extend(pending.file_system_edits);
        result
    }
}

impl RoverDb {
    /// An editable copy of the current text of `file_id`.
    pub fn document(&self, file_id: FileId) -> Option<Document> {
        let text = self.file_text(file_id)?;
        Some(Document::new(file_id, &*text))
    }

    /// Applies the modifications of `document` to its file.
    pub fn commit_document(&self, document: &Document) -> Result<AppliedChange, ChangeError> {
        let mut change = Change::new();
        change.edit_file(document.file_id(), document.pending_edit().clone());
        self.apply_change(change)
    }
}

#[cfg(test)]
mod tests {
    use rover_syntax::generated::SyntaxKind;

    use super::*;

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(TextSize::new(start), TextSize::new(end))
    }

    #[test]
    fn diffs() {
        let check = |old: &str, new: &str| {
            let edit = text_diff(old, new);
            assert_eq!(edit.apply(old), new, "{old:?} -> {new:?}");
            edit
        };
        assert!(check("same", "same").is_empty());
        assert_eq!(check("abc", "abXc").len(), 1);
        check("aaa", "aa");
        check("", "new");
        check("old", "");
        check("héllo wörld", "héllo wörld!");
        check("ab✓ab", "ab✗ab");
        let edit = check("fn a() { 1 }", "fn a() { 12 }");
        assert_eq!(edit.iter().next().unwrap().delete, range(10, 10));
    }

    #[test]
    fn composition() {
        let original = "0123456789";
        let check = |first: TextEdit, second: TextEdit| {
            let expected = second.apply(&first.apply(original));
            let composed = compose_text_edits(TextSize::of(original), &first, &second);
            assert_eq!(composed.apply(original), expected);
            composed
        };
        check(TextEdit::default(), TextEdit::insert(TextSize::new(3), "x"));
        check(TextEdit::replace(range(2, 4), "ab"), TextEdit::default());
        let composed = check(
            TextEdit::replace(range(2, 4), "abc"),
            TextEdit::insert(TextSize::new(9), "!"),
        );
        assert_eq!(composed.len(), 2);
        check(
            TextEdit::replace(range(2, 4), "abc"),
            TextEdit::replace(range(3, 7), "Z"),
        );
        check(
            TextEdit::from_indels(vec![
                Indel::delete(range(0, 2)),
                Indel::insert(TextSize::new(10), "end"),
            ])
            .unwrap(),
            TextEdit::from_indels(vec![
                Indel::insert(TextSize::new(0), "<"),
                Indel::delete(range(6, 11)),
            ])
            .unwrap(),
        );
        check(
            TextEdit::delete(range(0, 10)),
            TextEdit::insert(TextSize::new(0), "new"),
        );
    }

    #[test]
    fn document_edits() {
        let mut document = Document::new(FileId(0), "fn main() {\n    foo();\n}\n");
        assert_eq!(document.line_count(), 4);
        assert_eq!(document.line_end_offset(0), Some(TextSize::new(11)));
        assert_eq!(document.line_number(TextSize::new(14)), Some(1));
        document.replace_string(range(16, 19), "bar").unwrap();
        document.insert_string(TextSize::new(0), "// hi\n").unwrap();
        assert_eq!(document.text(), "// hi\nfn main() {\n    bar();\n}\n");
        assert_eq!(document.line_start_offset(2), Some(TextSize::new(18)));
        assert_eq!(document.modification_stamp(), 2);
        assert_eq!(
            document
                .pending_edit()
                .apply("fn main() {\n    foo();\n}\n"),
            document.text()
        );
        assert!(document.delete_string(range(0, 100)).is_err());
    }

    #[test]
    fn workspace_edit_merging() {
        let mut edit = WorkspaceEdit::new();
        assert!(edit.is_empty());
        edit.add_text_edit(FileId(1), TextEdit::insert(TextSize::new(0), "a"))
            .unwrap();
        edit.add_text_edit(FileId(1), TextEdit::insert(TextSize::new(5), "b"))
            .unwrap();
        assert!(
            edit.add_text_edit(FileId(1), TextEdit::replace(range(4, 6), "c"))
                .is_err()
        );
        let mut other = WorkspaceEdit::new();
        other
            .add_text_edit(FileId(2), TextEdit::delete(range(0, 1)))
            .unwrap();
        other.add_file_system_edit(FileSystemEdit::Delete {
            path: VfsPath::new_memory("/x.rs"),
        });
        edit.merge(other).unwrap();
        assert_eq!(edit.text_edit(FileId(1)).unwrap().len(), 2);
        assert_eq!(edit.file_system_edits.len(), 1);
        assert!(!edit.is_empty());
    }

    #[test]
    fn transaction_with_syntax_editor() {
        let db = RoverDb::new();
        let mut change = Change::new();
        change.set_file_text(
            VfsPath::new_memory("/main.rs"),
            "fn foo() {}\nfn bar() {}\n",
        );
        db.apply_change(change).unwrap();
        let file = db.vfs().file_id(&VfsPath::new_memory("/main.rs")).unwrap();

        let mut tx = PsiTransaction::new();
        let root = db.rust_syntax(file).unwrap();
        let foo = root
            .descendants()
            .find(|node| node.kind() == SyntaxKind::FUNCTION.raw())
            .unwrap();
        let replacement = rover_syntax::parser::parse_file_with_origin(
            "fn baz() { 1 }",
            rover_syntax::red::TreeOrigin::synthetic(),
        )
        .syntax_node()
        .first_child()
        .unwrap();
        let mut editor = SyntaxEditor::new(root.clone());
        editor.replace(foo, replacement);
        assert_eq!(tx.add_syntax_edit(editor).unwrap(), file);
        tx.commit_to_db(&db).unwrap();
        assert_eq!(
            &*db.file_text(file).unwrap(),
            "fn baz() { 1 }\nfn bar() {}\n"
        );

        let root = db.rust_syntax(file).unwrap();
        let bar = root
            .descendants()
            .filter(|node| node.kind() == SyntaxKind::FUNCTION.raw())
            .nth(1)
            .unwrap();
        let mut editor = SyntaxEditor::new(root);
        editor.delete(bar);
        tx.add_syntax_edit(editor).unwrap();
        tx.add_file_edit(file, TextEdit::insert(TextSize::new(0), "// head\n"))
            .unwrap();
        assert!(tx.has_pending_edits());

        let workspace_edit = tx.into_workspace_edit();
        let edit = workspace_edit.text_edit(file).unwrap();
        assert_eq!(
            edit.apply("fn foo() {}\nfn bar() {}\n"),
            "// head\nfn baz() { 1 }\n\n"
        );
        assert_eq!(
            &*db.file_text(file).unwrap(),
            "fn baz() { 1 }\nfn bar() {}\n"
        );
    }

    #[test]
    fn commit_document() {
        let db = RoverDb::new();
        let mut change = Change::new();
        let path = VfsPath::new_memory("/lib.rs");
        change.set_file_text(path.clone(), "struct S;\n");
        db.apply_change(change).unwrap();
        let file = db.vfs().file_id(&path).unwrap();
        let mut document = db.document(file).unwrap();
        document.insert_string(TextSize::new(0), "pub ").unwrap();
        db.commit_document(&document).unwrap();
        assert_eq!(&*db.file_text(file).unwrap(), "pub struct S;\n");
        assert_eq!(&*db.vfs().read_text(file).unwrap(), "pub struct S;\n");
    }
}
