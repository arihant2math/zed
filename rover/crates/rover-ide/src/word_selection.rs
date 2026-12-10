//! The headless replacement of IntelliJ's `ExtendWordSelectionHandler` machinery that the
//! Rust selection handlers plug into.

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind::WHITE_SPACE;
use rover_syntax::lexer::{Lexer, RsEscapesLexer, RsHighlightingLexer, TokenType};
use rover_syntax::red::SyntaxElement;
use rover_syntax::token_type::RS_COMMENTS;

pub mod comment_selectioners;
pub use self::comment_selectioners::*;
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

/// The language-independent handlers of the platform that apply to Rust files, registered
/// before the Rust ones.
pub static PLATFORM_WORD_SELECTION_HANDLERS: &[&dyn ExtendWordSelectionHandler] = &[
    &NaturalLanguageTextSelectioner,
    &WordSelectioner,
    &LineCommentSelectioner,
    &BlockCommentSelectioner,
];

/// IntelliJ's `WordSelectioner`: the range of any non-comment element plus the word or lexeme
/// at the caret.
pub struct WordSelectioner;

impl ExtendWordSelectionHandler for WordSelectioner {
    fn can_select(&self, e: &SyntaxElement) -> bool {
        !RS_COMMENTS.contains(e.kind())
    }

    fn select(
        &self,
        db: &RoverDb,
        e: &SyntaxElement,
        editor_text: &str,
        cursor_offset: TextSize,
    ) -> Option<Vec<TextRange>> {
        let _ = db;
        Some(abstract_word_select(
            e,
            editor_text,
            cursor_offset,
            self.can_select(e),
        ))
    }
}

/// `AbstractWordSelectioner.select`: the ranges of [`default_select`] if the selectioner
/// `can_select` the element, then the word or lexeme at the caret.
fn abstract_word_select(
    e: &SyntaxElement,
    editor_text: &str,
    cursor_offset: TextSize,
    can_select: bool,
) -> Vec<TextRange> {
    let mut ranges = if can_select {
        default_select(e, editor_text, cursor_offset).unwrap_or_default()
    } else {
        Vec::new()
    };
    ranges.extend(word_or_lexeme_selection_range(
        editor_text,
        cursor_offset,
        is_java_identifier_part,
    ));
    ranges
}

/// `ExtendWordSelectionHandlerBase.select`: the range of the element, whole lines included.
pub fn default_select(
    e: &SyntaxElement,
    editor_text: &str,
    cursor_offset: TextSize,
) -> Option<Vec<TextRange>> {
    let original_range = if e.kind() == WHITE_SPACE.raw() {
        expand_to_whitespace(e, cursor_offset)?
    } else {
        e.text_range()
    };
    assert!(
        usize::from(original_range.end()) <= editor_text.len(),
        "invalid element range {original_range:?}; text length={}",
        editor_text.len()
    );

    let ranges = expand_to_whole_line_with_symmetry(editor_text, Some(original_range), true);
    if ranges.len() == 1 && ranges.contains(&original_range) {
        return Some(expand_to_whole_line_with_symmetry(
            editor_text,
            Some(original_range),
            false,
        ));
    }
    Some(ranges)
}

/// `ExtendWordSelectionHandlerBase.expandToWhiteSpace`: the spaces and tabs of `element` around
/// the cursor.
fn expand_to_whitespace(element: &SyntaxElement, cursor_offset: TextSize) -> Option<TextRange> {
    let element_range = element.text_range();
    if !element_range.contains_inclusive(cursor_offset) {
        return None;
    }
    let text = element.text();
    let element_start = usize::from(element_range.start());
    let cursor = usize::from(cursor_offset);
    let is_expandable_at = |offset: usize| {
        offset
            .checked_sub(element_start)
            .and_then(|index| text.as_bytes().get(index))
            .is_some_and(|&b| is_expandable_whitespace(b))
    };

    let mut start = cursor;
    while start > 0 && is_expandable_at(start - 1) {
        start -= 1;
    }
    let mut end = cursor;
    while is_expandable_at(end) {
        end += 1;
    }

    if start == cursor && end == cursor {
        return None;
    }
    Some(TextRange::new(offset(start), offset(end)))
}

/// `SelectWordUtil.isExpandableWhiteSpace`.
fn is_expandable_whitespace(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

/// `ExtendWordSelectionHandlerBase.expandToWholeLine(text, range, isSymmetric)`.
pub fn expand_to_whole_line_with_symmetry(
    text: &str,
    range: Option<TextRange>,
    is_symmetric: bool,
) -> Vec<TextRange> {
    let mut result = Vec::new();
    let Some(range) = range else {
        return result;
    };
    assert!(usize::from(range.end()) <= text.len());

    if !range.substring(text).contains('\n') {
        result.push(range);
    }
    result.push(expanded_range(text, range, is_symmetric).unwrap_or(range));
    result
}

/// `ExtendWordSelectionHandlerBase.getExpandedRange`.
fn expanded_range(text: &str, range: TextRange, is_symmetric: bool) -> Option<TextRange> {
    let bytes = text.as_bytes();
    let text_length = bytes.len();
    let mut start_offset = usize::from(range.start());
    let mut end_offset = usize::from(range.end());
    let index1 = shift_backward(bytes, start_offset as isize - 1);
    if end_offset > start_offset && bytes[end_offset - 1] == b'\n' {
        end_offset -= 1;
    }
    let index2 = shift_forward(bytes, end_offset);

    let starts_line = index1 < 0 || bytes[index1 as usize] == b'\n';
    let ends_line = index2 == text_length || bytes[index2] == b'\n';
    if !starts_line && !ends_line {
        return None;
    }
    if is_symmetric && !(starts_line && ends_line) {
        return None;
    }
    if starts_line {
        start_offset = (index1 + 1) as usize;
    }
    if ends_line {
        end_offset = index2;
        if end_offset < text_length {
            end_offset += 1;
        }
    }
    Some(TextRange::new(offset(start_offset), offset(end_offset)))
}

/// `CharArrayUtil.shiftBackward(text, offset, " \t")`: the offset of the last non-blank
/// character at or before `offset`, `-1` if there is none.
fn shift_backward(bytes: &[u8], mut offset: isize) -> isize {
    while offset >= 0 && is_expandable_whitespace(bytes[offset as usize]) {
        offset -= 1;
    }
    offset
}

/// `CharArrayUtil.shiftForward(text, offset, " \t")`: the offset of the first non-blank
/// character at or after `offset`, the text length if there is none.
fn shift_forward(bytes: &[u8], mut offset: usize) -> usize {
    while offset < bytes.len() && is_expandable_whitespace(bytes[offset]) {
        offset += 1;
    }
    offset
}

fn offset(offset: usize) -> TextSize {
    TextSize::new(offset as u32)
}

/// `ExtendWordSelectionHandlerBase.expandToWholeLine(text, range)`.
pub fn expand_to_whole_line(text: &str, range: Option<TextRange>) -> Vec<TextRange> {
    expand_to_whole_line_with_symmetry(text, range, true)
}

/// `ExtendWordSelectionHandlerBase.expandToWholeLinesWithBlanks`.
pub fn expand_to_whole_lines_with_blanks(text: &str, range: TextRange) -> Vec<TextRange> {
    let bytes = text.as_bytes();
    let mut result = expand_to_whole_line(text, Some(range));

    let last = result.last().copied().unwrap_or(range);
    let mut start = usize::from(last.start());
    let mut end = usize::from(last.end());
    loop {
        let blank_line_end = shift_forward(bytes, end);
        if blank_line_end >= bytes.len() || bytes[blank_line_end] != b'\n' {
            break;
        }
        end = blank_line_end + 1;
    }
    if end == usize::from(last.end()) {
        while start > 0 && bytes[start - 1] == b'\n' {
            let blank_line_start = shift_backward(bytes, start as isize - 2);
            if blank_line_start <= 0 || bytes[blank_line_start as usize] != b'\n' {
                break;
            }
            start = blank_line_start as usize + 1;
        }
    }
    if start != usize::from(last.start()) || end != usize::from(last.end()) {
        result.push(TextRange::new(offset(start), offset(end)));
    }
    result
}

/// `Character.isJavaIdentifierPart`, the word characters of `SelectWordUtil`.
fn is_java_identifier_part(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// `SelectWordUtil.getWordSelectionRange`: the run of `is_word_part` characters at the caret.
fn word_selection_range(
    text: &str,
    cursor_offset: TextSize,
    is_word_part: impl Fn(char) -> bool,
) -> Option<TextRange> {
    word_range(text, usize::from(cursor_offset), is_word_part, |_| false)
}

/// `SelectWordUtil.getWordOrLexemeSelectionRange`: the word at the caret, not extending over
/// the boundaries of the highlighter's lexemes.
fn word_or_lexeme_selection_range(
    text: &str,
    cursor_offset: TextSize,
    is_word_part: impl Fn(char) -> bool + Copy,
) -> Option<TextRange> {
    let word = word_selection_range(text, cursor_offset, is_word_part)?;
    let lexemes = highlighter_lexemes(text, usize::from(word.end()));
    word_range(text, usize::from(cursor_offset), is_word_part, |offset| {
        is_lexeme_boundary(text, &lexemes, offset)
    })
}

fn word_range(
    text: &str,
    cursor_offset: usize,
    is_word_part: impl Fn(char) -> bool,
    is_boundary: impl Fn(usize) -> bool,
) -> Option<TextRange> {
    let char_at = |offset: usize| text.get(offset..).and_then(|rest| rest.chars().next());
    let char_before = |offset: usize| text.get(..offset).and_then(|head| head.chars().next_back());

    let length = text.len();
    if length == 0 {
        return None;
    }
    let mut cursor = cursor_offset.min(length);
    if cursor == length
        || cursor > 0
            && char_at(cursor).is_some_and(|c| !is_word_part(c))
            && char_before(cursor).is_some_and(&is_word_part)
    {
        cursor -= char_before(cursor)?.len_utf8();
    }

    if !char_at(cursor).is_some_and(&is_word_part) {
        return None;
    }
    let mut start = cursor;
    let mut end = cursor;
    while let Some(c) = char_before(start)
        && is_word_part(c)
        && !is_boundary(start)
    {
        start -= c.len_utf8();
    }
    while let Some(c) = char_at(end)
        && is_word_part(c)
        && (end == start || !is_boundary(end))
    {
        end += c.len_utf8();
    }
    Some(TextRange::new(offset(start), offset(end)))
}

/// The starts and types of the editor highlighter's tokens, up to the first one starting after
/// `until`.
fn highlighter_lexemes(text: &str, until: usize) -> Vec<(usize, TokenType)> {
    let mut lexer = RsHighlightingLexer::new(text);
    let mut lexemes = Vec::new();
    while let Some(token_type) = lexer.token_type() {
        let start = lexer.token_start();
        lexemes.push((start, token_type));
        if start > until {
            break;
        }
        lexer.advance();
    }
    lexemes
}

/// `EditorActionUtil.isLexemeBoundary`: whether a highlighter token of another type than the
/// previous one starts at `offset`.
fn is_lexeme_boundary(text: &str, lexemes: &[(usize, TokenType)], offset: usize) -> bool {
    if offset == 0 || offset >= text.len() || !text.is_char_boundary(offset) {
        return false;
    }
    let around = &text.as_bytes()[offset - 1..=offset];
    if around.iter().all(|&b| b <= b' ') {
        return false;
    }
    match lexemes.binary_search_by_key(&offset, |&(start, _)| start) {
        Ok(index) if index > 0 => lexemes[index].1 != lexemes[index - 1].1,
        _ => false,
    }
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
        let mut element = Some(e.clone());
        while let Some(e) = element {
            let Some(parent) = e.parent() else {
                return;
            };
            if Self::process_element(db, &e, text, cursor_offset, processor) {
                return;
            }
            element = Some(parent.into());
        }
    }

    fn process_element(
        db: &RoverDb,
        e: &SyntaxElement,
        text: &str,
        cursor_offset: TextSize,
        processor: &mut dyn FnMut(TextRange) -> bool,
    ) -> bool {
        let mut stop = false;
        let handlers = PLATFORM_WORD_SELECTION_HANDLERS
            .iter()
            .chain(ALL_WORD_SELECTION_HANDLERS)
            .filter(|handler| handler.can_select(e));
        for handler in handlers {
            let Some(ranges) = handler.select(db, e, text, cursor_offset) else {
                continue;
            };
            for range in ranges {
                stop |= processor(range);
            }
        }
        stop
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
        let mut lexer = lexer.lexer();
        lexer.start(
            editor_text,
            usize::from(literal_range.start()),
            usize::from(literal_range.end()),
            0,
        );
        let cursor = usize::from(cursor_offset);
        while let Some(token_type) = lexer.token_type() {
            let token_range =
                TextRange::new(offset(lexer.token_start()), offset(lexer.token_end()));
            if lexer.token_start() <= cursor && cursor < lexer.token_end() {
                if matches!(token_type, TokenType::Rust(_)) {
                    if let Some(word) =
                        word_selection_range(editor_text, cursor_offset, is_java_identifier_part)
                    {
                        result.push(TextRange::new(
                            word.start().max(token_range.start()),
                            word.end().min(token_range.end()),
                        ));
                    }
                } else {
                    result.push(token_range);
                }
                break;
            }
            lexer.advance();
        }
    }
}
