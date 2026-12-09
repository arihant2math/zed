//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RsJoinLinesHandler.kt

use rover_base::text::TextSize;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::framework::editor::Editor;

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
        todo!()
    }
}

fn join_comma_list(
    editor: &mut Editor,
    left_psi: &SyntaxToken,
    right_psi: &SyntaxToken,
) -> Option<TextSize> {
    todo!()
}

fn join_string_literal(editor: &mut Editor, offset_near: TextSize, end: TextSize) -> TextSize {
    todo!()
}
