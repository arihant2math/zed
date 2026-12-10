//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/RustRawLiteralHashesBalancer.kt

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::token_type::RS_RAW_LITERALS;

use crate::framework::editor::Editor;
use crate::typing::rs_enableable_backspace_handler_delegate::RsEnableableBackspaceHandlerDelegate;
use crate::typing::utils::{
    HighlighterIterator, TypedHandlerResult, UtilsDocumentExt, get_literal_dumb, is_valid_offset,
};

/// Inserts a `#` on the other side of a raw literal when a `#` is typed next to its hashes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsRawLiteralHashesInserter;

impl RsRawLiteralHashesInserter {
    /// Called before `c` is inserted at the caret of `editor`, whose file is committed to `db`.
    pub fn before_char_typed(
        &self,
        db: &RoverDb,
        c: char,
        editor: &mut Editor,
    ) -> TypedHandlerResult {
        if RsFile::from_file_id(db, editor.file_id()).is_none() {
            return TypedHandlerResult::Continue;
        }

        // We are only interested in handling typing '#'
        if c != '#' {
            return TypedHandlerResult::Continue;
        }

        let caret_offset = editor.caret_offset();
        let text = editor.text();
        if !is_valid_offset(i64::from(u32::from(caret_offset)) - 1, text) {
            return TypedHandlerResult::Continue;
        }

        // Get token type current cursor is, we are using caretOffset - 1 in order to properly
        // handle this case: r#""#<caret>, cases r<caret>#""# and <caret>r#""# will still work.
        let iterator =
            HighlighterIterator::new(text, caret_offset.saturating_sub(TextSize::new(1)));
        let Some((open_hashes, close_hashes)) = get_hashes_offsets(&iterator) else {
            return TypedHandlerResult::Continue;
        };

        if has_error_after_literal(db, editor, close_hashes.end()) {
            return TypedHandlerResult::Continue;
        }

        // Now detect on which side of the literal we are, and insert hash on the other one.
        // We are growing ranges in order to catch situations where caret is places directly
        // after last hash character.
        let insert_at = if open_hashes.grown(1).contains(caret_offset) {
            close_hashes.start()
        } else if close_hashes.grown(1).contains(caret_offset) {
            open_hashes.end()
        } else {
            return TypedHandlerResult::Continue;
        };
        if let Err(error) = editor.insert_string(insert_at, "#") {
            tracing::error!("cannot insert a raw literal hash: {error}");
        }

        TypedHandlerResult::Continue
    }
}

/// Deletes a `#` on the other side of a raw literal when a `#` next to its hashes is deleted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct RsRawLiteralHashesDeleter {
    enabled: bool,
    /// The opening and closing hashes of the literal before the deletion.
    offsets: Option<(TextRange, TextRange)>,
}

impl RsRawLiteralHashesDeleter {
    pub fn new() -> RsRawLiteralHashesDeleter {
        RsRawLiteralHashesDeleter::default()
    }
}

impl RsEnableableBackspaceHandlerDelegate for RsRawLiteralHashesDeleter {
    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    fn deleting(&mut self, db: &RoverDb, c: char, editor: &mut Editor) -> bool {
        if RsFile::from_file_id(db, editor.file_id()).is_none() {
            return false;
        }

        let caret_offset = editor.caret_offset();
        let text = editor.text();
        if !is_valid_offset(i64::from(u32::from(caret_offset)), text) {
            return false;
        }

        let iterator =
            HighlighterIterator::new(text, caret_offset.saturating_sub(TextSize::new(1)));

        // [get_hashes_offsets] is O(n) (n is literal length), so do not evaluate it when it's not needed.
        if c != '#'
            || !iterator
                .syntax_kind()
                .is_some_and(|kind| RS_RAW_LITERALS.contains(kind.raw()))
        {
            return false;
        }

        // We have to compute offsets here, because we still have our '#' in document.
        self.offsets = get_hashes_offsets(&iterator);
        self.offsets.is_some()
    }

    fn deleted(&mut self, _db: &RoverDb, _c: char, editor: &mut Editor) -> bool {
        // We want caret offset before deletion!
        let caret_offset = editor.caret_offset() + TextSize::new(1);
        let Some((open_hashes, close_hashes)) = self.offsets else {
            return false;
        };

        // Now detect on which side of the literal we are, and remove hash on the other one.
        // Remember that offsets apply to literal before deletion!
        // We are growing ranges in order to catch situations where caret is places directly
        // after last hash character.
        let delete_at = if open_hashes.grown(1).contains(caret_offset) {
            // -1 because left-closed ranges
            // -1 because open hash was deleted so offsets are now shifted right by 1
            close_hashes.end().checked_sub(TextSize::new(2))
        } else if close_hashes.grown(1).contains(caret_offset) {
            Some(open_hashes.start())
        } else {
            None
        };
        if let Some(offset) = delete_at
            && let Err(error) = editor.delete_char(offset)
        {
            tracing::error!("cannot delete a raw literal hash: {error}");
        }

        false
    }
}

/// The ranges of the opening and closing hashes of the valid raw literal at `iterator`, in
/// document offsets.
fn get_hashes_offsets(iterator: &HighlighterIterator<'_>) -> Option<(TextRange, TextRange)> {
    // We are only interested in valid raw literals
    let literal = get_literal_dumb(iterator)?;
    if !RS_RAW_LITERALS.contains(literal.element_type.raw()) {
        return None;
    }
    let offsets = literal.offsets()?;
    let open_delim = offsets.open_delim?;
    let close_delim = offsets.close_delim?;

    // Get rid of ugly quotes from our precious ranges (remember - we are operating on left-closed ranges),
    // and normalize them to real literal offsets.
    let start = iterator.start();
    Some((
        open_delim.shift_right(start).grown(-1),
        close_delim.shift_right(start + TextSize::new(1)).grown(-1),
    ))
}

/// Whether the line after `start` contains a syntax error.
fn has_error_after_literal(db: &RoverDb, editor: &Editor, start: TextSize) -> bool {
    let Some(root) = db.rust_syntax(editor.file_id()) else {
        return false;
    };
    let text = editor.text();
    let end = text[usize::from(start)..]
        .find('\n')
        .map_or(text.len(), |newline| usize::from(start) + newline);
    if usize::from(start) >= end {
        return false;
    }
    let range = TextRange::new(start, TextSize::new(end as u32));
    let is_error = |node: &SyntaxNode| node.kind() == SyntaxKind::ERROR.raw();
    let mut common_parent = match root.covering_element(range) {
        SyntaxElement::Node(node) => Some(node),
        SyntaxElement::Token(token) => token.parent(),
    };
    while let Some(parent) = common_parent.as_ref().and_then(|node| node.parent())
        && Some(parent.text_range()) == common_parent.as_ref().map(|node| node.text_range())
    {
        common_parent = Some(parent);
    }
    common_parent.is_some_and(|parent| {
        is_error(&parent)
            || parent
                .descendants()
                .any(|node| is_error(&node) && range.contains_range(node.text_range()))
    })
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::VfsPath;
    use rover_db::Change;

    use super::*;

    fn editor_with(db: &RoverDb, text: &str, caret: u32) -> Editor {
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let mut editor = Editor::for_file(db, file_id).unwrap();
        editor.move_caret_to_offset(TextSize::new(caret));
        editor
    }

    #[test]
    fn inserts_closing_hash() {
        let db = RoverDb::default();
        let mut editor = editor_with(&db, "fn f() { r#\"a\"#; }", 11);
        RsRawLiteralHashesInserter.before_char_typed(&db, '#', &mut editor);
        assert_eq!(editor.text(), "fn f() { r#\"a\"##; }");
    }

    #[test]
    fn deletes_closing_hash() {
        let db = RoverDb::default();
        let mut editor = editor_with(&db, "fn f() { r##\"a\"##; }", 12);
        let mut deleter = RsRawLiteralHashesDeleter::new();
        assert!(deleter.deleting(&db, '#', &mut editor));
        editor
            .delete_string(TextRange::new(TextSize::new(11), TextSize::new(12)))
            .unwrap();
        editor.move_caret_to_offset(TextSize::new(11));
        deleter.deleted(&db, '#', &mut editor);
        assert_eq!(editor.text(), "fn f() { r#\"a\"#; }");
    }
}
