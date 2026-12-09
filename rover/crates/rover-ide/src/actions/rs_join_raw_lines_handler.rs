//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RsJoinRawLinesHandler.kt

use rover_base::text::TextSize;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;

use crate::framework::editor::Editor;

/// Joins lines on "Join Lines" **before** the platform joins them: unwraps a block whose only
/// content is a tail expression and joins the lines of an end-of-line doc comment.
///
/// See [`RsJoinLinesHandler`](crate::actions::RsJoinLinesHandler).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsJoinRawLinesHandler;

impl RsJoinRawLinesHandler {
    /// Tries to join the lines of the unmodified document of `editor`, whose file is committed
    /// to `db`. `start` is the offset right after the last non-space char of the first line,
    /// `end` the offset of the first non-space char of the next line. Returns the offset to place
    /// the caret at, or `None` if this handler can't join the lines.
    pub fn try_join_raw_lines(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        start: TextSize,
        end: TextSize,
    ) -> Option<TextSize> {
        todo!()
    }

    /// This handler joins raw lines only.
    pub fn try_join_lines(
        &self,
        _db: &RoverDb,
        _editor: &mut Editor,
        _start: TextSize,
        _end: TextSize,
    ) -> Option<TextSize> {
        None
    }
}

/// Joins the lines of an end-of-line doc comment, removing the `///` or `//!` prefix of the
/// second line. Normally this is handled by the commenter, but Rust has different styles of
/// documentation comments.
fn join_line_doc_comment(editor: &mut Editor, start: TextSize, end: TextSize) -> Option<TextSize> {
    todo!()
}

fn try_join_single_expression_block(
    db: &RoverDb,
    editor: &mut Editor,
    file: &RsFile,
    start: TextSize,
) -> Option<TextSize> {
    todo!()
}
