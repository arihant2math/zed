//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/RsEnterInLineCommentHandler.kt

use rover_base::text::TextSize;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::framework::editor::Editor;
use crate::typing::utils::EnterHandlerResult;

/// Continues a line comment or an end-of-line doc comment on the next line when Enter is
/// pressed inside it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsEnterInLineCommentHandler;

impl RsEnterInLineCommentHandler {
    /// Called before the line break is inserted at `caret_offset` of the document of `editor`.
    /// The handler may modify the document and move `caret_offset` (where the line break is
    /// inserted) and `caret_advance` (how far the caret moves after it).
    pub fn preprocess_enter(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        caret_offset: &mut TextSize,
        caret_advance: &mut TextSize,
    ) -> EnterHandlerResult {
        todo!()
    }
}

/// Whether `element` is whitespace at the end of a line containing `caret_offset`:
///
/// ```text
/// fooo  <caret>
///
///
/// ```
///
/// but not
///
/// ```text
/// fooo
///
/// <caret>
/// ```
fn is_eol_whitespace(element: &SyntaxElement, caret_offset: TextSize) -> bool {
    todo!()
}
