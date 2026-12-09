//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RsJoinLinesHandler.kt

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::SyntaxToken;
use rover_syntax::token_type::RS_STRING_LITERALS;

use crate::formatter::impl_::utils::CommaList;
use crate::framework::action::find_element_at;
use crate::framework::editor::Editor;
use crate::typing::utils::UtilsCharSequenceExt;

/// Fixes up lines **after** they have been joined by "Join Lines": removes the line break of a
/// comma list before its closing brace and joins the lines of a string literal.
///
/// See [`RsJoinRawLinesHandler`](crate::actions::RsJoinRawLinesHandler).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsJoinLinesHandler;

impl RsJoinLinesHandler {
    /// Tries to join the lines of the document of `editor`, whose file is committed to `db`,
    /// where the whitespace between them spans `offset_near..end` (part of it is already
    /// stripped). Returns the offset to place the caret at, or `None` if this handler can't join
    /// the lines.
    pub fn try_join_lines(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        offset_near: TextSize,
        end: TextSize,
    ) -> Option<TextSize> {
        let file = RsFile::from_file_id(db, editor.file_id())?;
        let root = file.syntax_node(db).syntax().clone();

        let left_psi = find_element_at(&root, offset_near)?;
        let right_psi = find_element_at(&root, end)?;

        if let Some(caret) = join_comma_list(editor, &left_psi, &right_psi) {
            return Some(caret);
        }

        if left_psi != right_psi {
            return None;
        }

        if RS_STRING_LITERALS.contains(left_psi.kind()) {
            return Some(join_string_literal(editor, offset_near, end));
        }
        None
    }
}

fn join_comma_list(
    editor: &mut Editor,
    left_psi: &SyntaxToken,
    right_psi: &SyntaxToken,
) -> Option<TextSize> {
    if left_psi.kind() != SyntaxKind::COMMA.raw() {
        return None;
    }
    let parent_kind = SyntaxKind::from_raw(left_psi.parent()?.kind())?;
    let list = CommaList::for_element(parent_kind)?;
    if right_psi.kind() != list.closing_brace.raw() {
        return None;
    }
    let replace_with = if list.needs_space_before_closing_brace() {
        " "
    } else {
        ""
    };
    let left_offset = left_psi.text_range().start();
    let range = TextRange::new(left_offset, right_psi.text_range().start());
    if let Err(error) = editor.replace_string(range, replace_with) {
        tracing::error!("failed to join a comma list: {error}");
        return None;
    }
    Some(left_offset)
}

fn join_string_literal(editor: &mut Editor, offset_near: TextSize, end: TextSize) -> TextSize {
    let text = editor.text().as_bytes();

    let mut start = i64::from(u32::from(offset_near));

    // Strip newline escape
    let escaped_newline = usize::try_from(start + 1)
        .ok()
        .and_then(|len| editor.text().get(..len))
        .is_some_and(|prefix| prefix.ends_with_unescaped_backslash());
    if escaped_newline {
        start -= 1;
        while start >= 0 && matches!(text.get(start as usize), Some(b' ' | b'\t')) {
            start -= 1;
        }
    }

    let from = TextSize::new((start + 1) as u32);
    if let Err(error) = editor.replace_string(TextRange::new(from, end), " ") {
        tracing::error!("failed to join a string literal: {error}");
    }
    from
}
