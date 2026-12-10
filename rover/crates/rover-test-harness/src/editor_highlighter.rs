//! The lexer-based highlighter of an editor, the platform's `LexerEditorHighlighter`: the
//! highlighting tokens of the document, updated incrementally on document changes by
//! restarting the Rust highlighting lexer at a token before the change and reusing the old
//! tokens from the first one the restarted lexer reaches unchanged.

use std::ops::Range;

use rover_syntax::lexer::{Lexer, RsHighlightingLexer, TokenType};

const INITIAL_STATE: u32 = 0;

/// A token of the highlighter, with the lexer state at its start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlighterSegment {
    pub range: Range<usize>,
    pub token_type: TokenType,
    pub state: u32,
}

/// A change of the document: `old_len` bytes at `offset` replaced by `new_len` bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DocumentChange {
    pub offset: usize,
    pub old_len: usize,
    pub new_len: usize,
}

impl DocumentChange {
    /// The smallest change turning `old` into `new`, `None` if they are equal.
    pub fn between(old: &str, new: &str) -> Option<DocumentChange> {
        if old == new {
            return None;
        }
        let mut prefix = old
            .bytes()
            .zip(new.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        while !old.is_char_boundary(prefix) || !new.is_char_boundary(prefix) {
            prefix -= 1;
        }
        let max_suffix = old.len().min(new.len()) - prefix;
        let mut suffix = old
            .bytes()
            .rev()
            .zip(new.bytes().rev())
            .take(max_suffix)
            .take_while(|(a, b)| a == b)
            .count();
        while !old.is_char_boundary(old.len() - suffix) || !new.is_char_boundary(new.len() - suffix)
        {
            suffix -= 1;
        }
        Some(DocumentChange {
            offset: prefix,
            old_len: old.len() - prefix - suffix,
            new_len: new.len() - prefix - suffix,
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct EditorHighlighter {
    segments: Vec<HighlighterSegment>,
}

impl EditorHighlighter {
    /// `setText(text)`: the highlighter of a document with `text`.
    pub fn new(text: &str) -> EditorHighlighter {
        EditorHighlighter {
            segments: lex(text, 0, INITIAL_STATE, |_| false),
        }
    }

    /// The tokens of the document, `createIterator(0)` read to its end.
    pub fn segments(&self) -> &[HighlighterSegment] {
        &self.segments
    }

    /// `documentChanged`: updates the tokens after `change` turned the document into `text`.
    pub fn document_changed(&mut self, text: &str, change: DocumentChange) {
        if self.segments.is_empty() {
            *self = EditorHighlighter::new(text);
            return;
        }
        let mut start_index = self.find_segment_index(change.offset).saturating_sub(2);
        while start_index > 0 && self.segments[start_index].state != INITIAL_STATE {
            start_index -= 1;
        }
        let restart = &self.segments[start_index];
        let new_end_offset = change.offset + change.new_len;
        let mut old_end_index = self.segments.len();
        let inserted = lex(text, restart.range.start, restart.state, |token| {
            if token.range.start < new_end_offset || token.state != INITIAL_STATE {
                return false;
            }
            let shifted_start = token.range.start - change.new_len + change.old_len;
            let index = self.find_segment_index(shifted_start);
            let old = &self.segments[index];
            let unchanged = old.range.start == shifted_start
                && old.token_type == token.token_type
                && old.state == token.state;
            if unchanged {
                old_end_index = index;
            }
            unchanged
        });
        for segment in &mut self.segments[old_end_index..] {
            segment.range = segment.range.start - change.old_len + change.new_len
                ..segment.range.end - change.old_len + change.new_len;
        }
        self.segments.splice(start_index..old_end_index, inserted);
    }

    /// `SegmentArray.findSegmentIndex`: the index of the token containing `offset`, the last
    /// token for the end of the document.
    fn find_segment_index(&self, offset: usize) -> usize {
        self.segments
            .partition_point(|segment| segment.range.end <= offset)
            .min(self.segments.len() - 1)
    }
}

/// The tokens of `text` from `start_offset` lexed from `state`, up to the end or the first
/// token `stop` accepts.
fn lex(
    text: &str,
    start_offset: usize,
    state: u32,
    mut stop: impl FnMut(&HighlighterSegment) -> bool,
) -> Vec<HighlighterSegment> {
    let mut lexer = RsHighlightingLexer::default();
    lexer.start(text, start_offset, text.len(), state);
    let mut segments = Vec::new();
    while let Some(token_type) = lexer.token_type() {
        let segment = HighlighterSegment {
            range: lexer.token_start()..lexer.token_end(),
            token_type,
            state: lexer.state(),
        };
        if stop(&segment) {
            break;
        }
        segments.push(segment);
        lexer.advance();
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_change(before: &str, after: &str) {
        let mut highlighter = EditorHighlighter::new(before);
        let change = DocumentChange::between(before, after).expect("a change");
        highlighter.document_changed(after, change);
        assert_eq!(
            highlighter.segments(),
            EditorHighlighter::new(after).segments()
        );
    }

    #[test]
    fn change_between_texts() {
        assert_eq!(
            DocumentChange::between("abc", "abxc"),
            Some(DocumentChange {
                offset: 2,
                old_len: 0,
                new_len: 1
            })
        );
        assert_eq!(
            DocumentChange::between("aaa", "aa"),
            Some(DocumentChange {
                offset: 2,
                old_len: 1,
                new_len: 0
            })
        );
        assert_eq!(
            DocumentChange::between("é", "è").map(|it| it.offset),
            Some(0)
        );
        assert_eq!(DocumentChange::between("a", "a"), None);
    }

    #[test]
    fn incremental_update_matches_full_lexing() {
        check_change("fn main() {}", "fn main() { let x = 1; }");
        check_change("fn main() { \"a\\nb\" }", "fn main() { \"a\\n\\tb\" }");
        check_change("/* a */ fn f() {}", "/* a  fn f() {}");
        check_change("fn f() {}", "");
    }
}
