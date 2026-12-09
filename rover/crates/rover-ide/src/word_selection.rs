//! The headless replacement of IntelliJ's `ExtendWordSelectionHandler` machinery that the
//! Rust selection handlers plug into.

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::lexer::RsEscapesLexer;
use rover_syntax::red::SyntaxElement;

pub mod rs_block_selection_handler;
pub use self::rs_block_selection_handler::*;
pub mod rs_field_like_selection_handler;
pub use self::rs_field_like_selection_handler::*;
pub mod rs_group_selection_handler;
pub use self::rs_group_selection_handler::*;
pub mod rs_list_selection_handler;
pub use self::rs_list_selection_handler::*;
pub mod rs_macro_call_selection_handler;
pub use self::rs_macro_call_selection_handler::*;
pub mod rs_string_literal_selection_handler;
pub use self::rs_string_literal_selection_handler::*;

/// Contributes the ranges "Extend Selection" steps through for an element.
pub trait ExtendWordSelectionHandler: Sync {
    fn can_select(&self, e: &SyntaxElement) -> bool;

    /// The ranges to select, from the smallest to the largest. `editor_text` is the text of the
    /// document `e` and `cursor_offset` belong to.
    fn select(
        &self,
        db: &RoverDb,
        e: &SyntaxElement,
        editor_text: &str,
        cursor_offset: TextSize,
    ) -> Option<Vec<TextRange>> {
        let _ = db;
        default_select(e, editor_text, cursor_offset)
    }
}

/// The handlers registered by the Rust plugin, in registration order.
pub static ALL_WORD_SELECTION_HANDLERS: &[&dyn ExtendWordSelectionHandler] = &[
    &RsStringLiteralSelectionHandler,
    &RsBlockSelectionHandler,
    &RsGroupSelectionHandler,
    &RsFieldLikeSelectionHandler,
    &RsListSelectionHandler,
    &RsMacroCallSelectionHandler,
];

/// `ExtendWordSelectionHandlerBase.select`: the range of the element, whole lines included.
pub fn default_select(
    e: &SyntaxElement,
    editor_text: &str,
    cursor_offset: TextSize,
) -> Option<Vec<TextRange>> {
    todo!()
}

/// `ExtendWordSelectionHandlerBase.expandToWholeLine(text, range, isSymmetric)`.
pub fn expand_to_whole_line_with_symmetry(
    text: &str,
    range: Option<TextRange>,
    is_symmetric: bool,
) -> Vec<TextRange> {
    todo!()
}

/// `ExtendWordSelectionHandlerBase.expandToWholeLine(text, range)`.
pub fn expand_to_whole_line(text: &str, range: Option<TextRange>) -> Vec<TextRange> {
    todo!()
}

/// `ExtendWordSelectionHandlerBase.expandToWholeLinesWithBlanks`.
pub fn expand_to_whole_lines_with_blanks(text: &str, range: TextRange) -> Vec<TextRange> {
    todo!()
}

/// IntelliJ's `SelectWordUtil`.
pub struct SelectWordUtil;

impl SelectWordUtil {
    /// Passes the ranges of all [`ALL_WORD_SELECTION_HANDLERS`] applicable to `e` to `processor`,
    /// until it returns `true`.
    pub fn process_ranges(
        db: &RoverDb,
        e: &SyntaxElement,
        text: &str,
        cursor_offset: TextSize,
        processor: &mut dyn FnMut(TextRange) -> bool,
    ) {
        todo!()
    }

    /// Adds the ranges of the word around `cursor_offset` in `literal_range` to `result`, not
    /// splitting escape sequences of the literal.
    pub fn add_word_honoring_escape_sequences(
        editor_text: &str,
        literal_range: TextRange,
        cursor_offset: TextSize,
        lexer: RsEscapesLexer,
        result: &mut Vec<TextRange>,
    ) {
        todo!()
    }
}
