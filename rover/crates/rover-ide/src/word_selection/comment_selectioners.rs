//! The selection handlers of the platform for comments: their words, sentences and paragraphs,
//! the runs of line comments and the contents of block comments.

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind::WHITE_SPACE;
use rover_syntax::red::SyntaxElement;
use rover_syntax::token_type::{RS_COMMENTS, RS_DOC_COMMENTS};

use super::{
    ExtendWordSelectionHandler, abstract_word_select, expand_to_whole_line,
    is_java_identifier_part, word_selection_range,
};
use crate::commenter::RsCommenter;

fn is_comment(e: &SyntaxElement) -> bool {
    RS_COMMENTS.contains(e.kind())
}

/// IntelliJ's `LineCommentSelectioner`: the word at the caret, the comment and the run of
/// comments separated by whitespace only around it.
pub struct LineCommentSelectioner;

impl ExtendWordSelectionHandler for LineCommentSelectioner {
    fn can_select(&self, e: &SyntaxElement) -> bool {
        is_comment(e) && !RsCommenter.is_documentation_comment(e.as_token())
    }

    fn select(
        &self,
        db: &RoverDb,
        e: &SyntaxElement,
        editor_text: &str,
        cursor_offset: TextSize,
    ) -> Option<Vec<TextRange>> {
        let _ = db;
        let mut result = abstract_word_select(e, editor_text, cursor_offset, self.can_select(e));
        let first_comment = farthest_comment(e, SyntaxElement::prev_sibling_or_token);
        let last_comment = farthest_comment(e, SyntaxElement::next_sibling_or_token);
        result.extend(expand_to_whole_line(
            editor_text,
            Some(TextRange::new(
                first_comment.text_range().start(),
                last_comment.text_range().end(),
            )),
        ));
        Some(result)
    }
}

/// The last comment met walking from `element` with `step` over comments and whitespace,
/// `element` itself if there is none.
fn farthest_comment(
    element: &SyntaxElement,
    step: fn(&SyntaxElement) -> Option<SyntaxElement>,
) -> SyntaxElement {
    let mut comment = element.clone();
    let mut next = Some(element.clone());
    while let Some(e) = next {
        if is_comment(&e) {
            comment = e.clone();
        } else if e.kind() != WHITE_SPACE.raw() {
            break;
        }
        next = step(&e);
    }
    comment
}

/// IntelliJ's `BlockCommentSelectioner`: the contents of a block comment.
pub struct BlockCommentSelectioner;

impl ExtendWordSelectionHandler for BlockCommentSelectioner {
    fn can_select(&self, e: &SyntaxElement) -> bool {
        is_comment(e) && !RS_DOC_COMMENTS.contains(e.kind())
    }

    fn select(
        &self,
        db: &RoverDb,
        e: &SyntaxElement,
        editor_text: &str,
        cursor_offset: TextSize,
    ) -> Option<Vec<TextRange>> {
        let _ = (db, editor_text, cursor_offset);
        let block_start = RsCommenter.block_comment_prefix();
        let block_end = RsCommenter.block_comment_suffix();
        let text = e.text();
        if !text.starts_with(block_start) || !text.ends_with(block_end) {
            return None;
        }
        let range = e.text_range();
        Some(vec![TextRange::new(
            range.start() + TextSize::of(block_start),
            range.end() - TextSize::of(block_end),
        )])
    }
}

/// IntelliJ's `NaturalLanguageTextSelectioner`: the words, parenthesized parts, sentences and
/// paragraphs of comments.
pub struct NaturalLanguageTextSelectioner;

const NATURAL: &[char] = &[
    '(', ')', '.', ',', ':', ';', '!', '?', '$', '@', '%', '"', '\'', '<', '>', '[', ']', '_',
];

const SENTENCE_END: &[char] = &['.', '!', '?'];

impl ExtendWordSelectionHandler for NaturalLanguageTextSelectioner {
    fn can_select(&self, e: &SyntaxElement) -> bool {
        is_comment(e)
    }

    fn select(
        &self,
        db: &RoverDb,
        e: &SyntaxElement,
        editor_text: &str,
        cursor_offset: TextSize,
    ) -> Option<Vec<TextRange>> {
        let _ = db;
        let mut result = Vec::new();
        result.extend(word_selection_range(editor_text, cursor_offset, |c| {
            is_java_identifier_part(c) || c == '\''
        }));
        result.extend(word_selection_range(editor_text, cursor_offset, |c| {
            is_java_identifier_part(c) || c == '\'' || c == '-'
        }));

        if let Some(mut range) = expand_selection(e, editor_text, cursor_offset, cursor_offset) {
            result.push(range);
            while let Some(next) = expand_selection(e, editor_text, range.start(), range.end()) {
                if range.contains_range(next) {
                    break;
                }
                result.push(next);
                range = next;
            }
        }
        Some(result)
    }
}

fn expand_selection(
    e: &SyntaxElement,
    editor_text: &str,
    selection_start: TextSize,
    selection_end: TextSize,
) -> Option<TextRange> {
    let range = e.text_range();
    if selection_start <= range.start() || selection_end >= range.end() {
        return None;
    }
    let shift = range.start();
    let text = range.substring(editor_text);
    let start = usize::from(selection_start - shift);
    let end = usize::from(selection_end - shift);

    let mut best = find_sentence_range(text, start, end)?;
    best = narrow_range(best, find_custom_range(text, start, end, '"', '"'));
    best = narrow_range(best, find_custom_range(text, start, end, '(', ')'));
    best = narrow_range(best, find_custom_range(text, start, end, '<', '>'));
    best = narrow_range(best, find_custom_range(text, start, end, '[', ']'));

    if !find_natural_range(text, start, end).contains_range(best) {
        return None;
    }

    let paragraph = find_paragraph_range(text, start, end);
    if best == range_of(start, end) || !paragraph.contains_range(best) {
        return Some(paragraph.shift_right(shift));
    }
    Some(best.shift_right(shift))
}

fn narrow_range(best: TextRange, candidate: Option<TextRange>) -> TextRange {
    candidate
        .filter(|it| best.contains_range(*it))
        .unwrap_or(best)
}

fn find_paragraph_range(text: &str, start: usize, end: usize) -> TextRange {
    let paragraph_start = last_index_of(text, "\n\n", start);
    match text.get(end..).and_then(|rest| rest.find("\n\n")) {
        Some(index) if paragraph_start.is_none_or(|it| it < end + index) => {
            range_of(paragraph_start.map_or(0, |it| it + 2), end + index)
        }
        _ => range_of(0, text.len()),
    }
}

fn find_custom_range(
    text: &str,
    start: usize,
    end: usize,
    start_char: char,
    end_char: char,
) -> Option<TextRange> {
    let prev = last_index_of(text, start_char.encode_utf8(&mut [0; 4]), start)?;
    let next = end + text.get(end..)?.find(end_char)?;
    let contains = |from: usize, to: usize, c: char| {
        from < to && text.get(from..to).is_some_and(|it| it.contains(c))
    };
    if contains(prev + 1, start, end_char) || contains(end, next, start_char) {
        return None;
    }
    if prev + 1 < start || next > end {
        return Some(range_of(prev + 1, next));
    }
    Some(range_of(prev, next + 1))
}

fn find_sentence_range(text: &str, start: usize, end: usize) -> Option<TextRange> {
    let mut sentence_start = start;
    while let Some(c) = char_before(text, sentence_start) {
        if start - sentence_start > 1000 {
            return None;
        }
        let prev = sentence_start - c.len_utf8();
        if is_sentence_end(text, prev) || !is_natural(c) {
            break;
        }
        sentence_start = prev;
    }

    let mut sentence_end = char_before(text, end).map_or(end, |c| end - c.len_utf8());
    while let Some(c) = char_at(text, sentence_end) {
        let prev = sentence_end;
        sentence_end += c.len_utf8();
        if sentence_end.saturating_sub(end) > 1000 {
            return None;
        }
        if is_sentence_end(text, prev) {
            break;
        }
    }

    while sentence_start < sentence_end
        && let Some(c) = char_at(text, sentence_start)
        && is_java_whitespace(c)
    {
        sentence_start += c.len_utf8();
    }
    Some(range_of(sentence_start, sentence_end))
}

fn is_sentence_end(text: &str, offset: usize) -> bool {
    char_at(text, offset).is_some_and(|c| {
        SENTENCE_END.contains(&c)
            && char_at(text, offset + c.len_utf8()).is_none_or(is_java_whitespace)
    })
}

fn find_natural_range(text: &str, mut start: usize, mut end: usize) -> TextRange {
    while let Some(c) = char_before(text, start)
        && is_natural(c)
    {
        start -= c.len_utf8();
    }
    while let Some(c) = char_at(text, end)
        && is_natural(c)
    {
        end += c.len_utf8();
    }
    range_of(start, end)
}

fn is_natural(c: char) -> bool {
    is_java_whitespace(c) || c.is_alphanumeric() || NATURAL.contains(&c)
}

/// `Character.isWhitespace`.
fn is_java_whitespace(c: char) -> bool {
    matches!(c, '\u{1c}'..='\u{1f}')
        || c.is_whitespace() && !matches!(c, '\u{85}' | '\u{a0}' | '\u{2007}' | '\u{202f}')
}

/// `String.lastIndexOf(pattern, from)`: the last occurrence of `pattern` starting at or before
/// `from`.
fn last_index_of(text: &str, pattern: &str, from: usize) -> Option<usize> {
    let last = from.min(text.len().checked_sub(pattern.len())?);
    (0..=last)
        .rev()
        .find(|&i| text.as_bytes()[i..].starts_with(pattern.as_bytes()))
}

fn char_at(text: &str, offset: usize) -> Option<char> {
    text.get(offset..)?.chars().next()
}

fn char_before(text: &str, offset: usize) -> Option<char> {
    text.get(..offset)?.chars().next_back()
}

fn range_of(start: usize, end: usize) -> TextRange {
    TextRange::new(TextSize::new(start as u32), TextSize::new(end as u32))
}
