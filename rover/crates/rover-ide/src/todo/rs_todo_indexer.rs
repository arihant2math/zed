//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/todo/RsTodoIndexer.kt

use rover_syntax::generated::SyntaxKind::{self, EXCL, IDENTIFIER};
use rover_syntax::lexer::{Lexer, RsLexer};
use rover_syntax::parser::LEXER_VERSION;
use rover_syntax::token_type::RS_COMMENTS;

/// The contexts a word occurrence is indexed in, IntelliJ's `UsageSearchContext`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct UsageSearchContext;

impl UsageSearchContext {
    pub const IN_CODE: u32 = 0x1;
    pub const IN_COMMENTS: u32 = 0x2;
    pub const IN_STRINGS: u32 = 0x4;
    pub const IN_FOREIGN_LANGUAGES: u32 = 0x8;
    pub const IN_PLAIN_TEXT: u32 = 0x10;
}

/// Receives the word occurrences and TODO items found by an indexing lexer.
pub trait OccurrenceConsumer {
    /// Records the word `text[start..end]` occurring in the contexts of `mask`.
    fn add_occurrence(&mut self, text: &str, start: usize, end: usize, mask: u32);

    /// Counts the TODO items matched by the index patterns in `token_text`.
    fn inc_todo_occurrences(&mut self, token_text: &str);
}

/// A TODO indexer that drives a lexer over the file text, IntelliJ's `LexerBasedTodoIndexer`.
pub trait LexerBasedTodoIndexer {
    fn version(&self) -> u32;

    fn create_lexer<'a>(
        &self,
        consumer: &'a mut dyn OccurrenceConsumer,
    ) -> Box<dyn Lexer<'a, TokenType = SyntaxKind> + 'a>;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsTodoIndexer;

impl RsTodoIndexer {
    const VERSION: u32 = 2;
}

impl LexerBasedTodoIndexer for RsTodoIndexer {
    fn version(&self) -> u32 {
        LEXER_VERSION + Self::VERSION
    }

    fn create_lexer<'a>(
        &self,
        consumer: &'a mut dyn OccurrenceConsumer,
    ) -> Box<dyn Lexer<'a, TokenType = SyntaxKind> + 'a> {
        Box::new(RsFilterLexer {
            base: BaseFilterLexer::new(RsLexer::default(), consumer),
        })
    }
}

/// A lexer that feeds the tokens it passes over to an [`OccurrenceConsumer`], IntelliJ's
/// `BaseFilterLexer`.
pub struct BaseFilterLexer<'a> {
    pub delegate: RsLexer<'a>,
    pub consumer: &'a mut dyn OccurrenceConsumer,
}

impl<'a> BaseFilterLexer<'a> {
    pub fn new(delegate: RsLexer<'a>, consumer: &'a mut dyn OccurrenceConsumer) -> Self {
        BaseFilterLexer { delegate, consumer }
    }

    /// Records every word of the current token.
    pub fn scan_words_in_token(
        &mut self,
        occurrence_mask: u32,
        may_have_file_refs: bool,
        may_have_escapes: bool,
    ) {
        let text = self.delegate.buffer_sequence();
        let (start, end) = (self.delegate.token_start(), self.delegate.token_end());
        scan_words(
            text,
            start,
            end,
            may_have_escapes,
            |word_start, word_end| {
                self.consumer
                    .add_occurrence(text, word_start, word_end, occurrence_mask);
            },
        );
        if may_have_file_refs {
            self.process_possible_complex_file_name(text, start, end);
        }
    }

    fn process_possible_complex_file_name(&mut self, text: &str, start: usize, end: usize) {
        let is_separator = |byte: &u8| matches!(byte, b'/' | b'\\');
        let bytes = text.as_bytes();
        let mut start = start;
        while start < end {
            let offset = bytes[start..end]
                .iter()
                .position(is_separator)
                .map_or(end, |it| start + it);
            if start != offset {
                self.consumer.add_occurrence(
                    text,
                    start,
                    offset,
                    UsageSearchContext::IN_FOREIGN_LANGUAGES,
                );
            }
            start = offset + 1;
        }
    }

    /// Records the whole current token as a single occurrence.
    pub fn add_occurrence_in_token(&mut self, occurrence_mask: u32) {
        self.consumer.add_occurrence(
            self.delegate.buffer_sequence(),
            self.delegate.token_start(),
            self.delegate.token_end(),
            occurrence_mask,
        );
    }

    /// Counts the TODO items in the current token.
    pub fn advance_todo_item_counts_in_token(&mut self) {
        self.consumer
            .inc_todo_occurrences(self.delegate.token_text());
    }
}

/// The longest word that is indexed.
const MAX_WORD_LENGTH: usize = 100;

/// Java's `Character.isJavaIdentifierStart` without `$`, plus the ASCII alphanumerics.
fn is_word_char(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || c == '_';
    }
    c.is_alphabetic()
        || matches!(
            c,
            '\u{a2}'..='\u{a5}'
                | '\u{58f}'
                | '\u{60b}'
                | '\u{7fe}'..='\u{7ff}'
                | '\u{9f2}'..='\u{9f3}'
                | '\u{9fb}'
                | '\u{af1}'
                | '\u{bf9}'
                | '\u{e3f}'
                | '\u{17db}'
                | '\u{203f}'..='\u{2040}'
                | '\u{2054}'
                | '\u{20a0}'..='\u{20c0}'
                | '\u{a838}'
                | '\u{fdfc}'
                | '\u{fe33}'..='\u{fe34}'
                | '\u{fe4d}'..='\u{fe4f}'
                | '\u{fe69}'
                | '\u{ff04}'
                | '\u{ff3f}'
                | '\u{ffe0}'..='\u{ffe1}'
                | '\u{ffe5}'..='\u{ffe6}'
        )
}

/// Calls `processor` with the range of every maximal run of word characters in
/// `text[start..end]`, IntelliJ's `IdTableBuilding.scanWords`.
fn scan_words(
    text: &str,
    start: usize,
    end: usize,
    may_have_escapes: bool,
    mut processor: impl FnMut(usize, usize),
) {
    let mut chars = text[start..end].char_indices();
    let offset = |index: usize| start + index;
    loop {
        let word_start;
        let mut word_end;
        loop {
            let Some((index, c)) = chars.next() else {
                return;
            };
            if is_word_char(c) {
                word_start = offset(index);
                word_end = offset(index + c.len_utf8());
                break;
            }
            if may_have_escapes && c == '\\' {
                chars.next();
            }
        }
        for (index, c) in chars.by_ref() {
            if !is_word_char(c) {
                break;
            }
            word_end = offset(index + c.len_utf8());
        }
        if text[word_start..word_end].encode_utf16().count() > MAX_WORD_LENGTH {
            continue;
        }
        processor(word_start, word_end);
    }
}

struct RsFilterLexer<'a> {
    base: BaseFilterLexer<'a>,
}

impl RsFilterLexer<'_> {
    /// The type of the token after the current one, without moving the lexer.
    fn next_token(&mut self) -> Option<SyntaxKind> {
        let delegate = &mut self.base.delegate;
        let buffer = delegate.buffer_sequence();
        let (start, end, state) = (
            delegate.token_start(),
            delegate.buffer_end(),
            delegate.state(),
        );
        delegate.advance();
        let token_type = delegate.token_type();
        delegate.start(buffer, start, end, state);
        token_type
    }
}

impl<'a> Lexer<'a> for RsFilterLexer<'a> {
    type TokenType = SyntaxKind;

    fn start(
        &mut self,
        buffer: &'a str,
        start_offset: usize,
        end_offset: usize,
        initial_state: u32,
    ) {
        self.base
            .delegate
            .start(buffer, start_offset, end_offset, initial_state);
    }

    fn state(&self) -> u32 {
        self.base.delegate.state()
    }

    fn token_type(&self) -> Option<SyntaxKind> {
        self.base.delegate.token_type()
    }

    fn token_start(&self) -> usize {
        self.base.delegate.token_start()
    }

    fn token_end(&self) -> usize {
        self.base.delegate.token_end()
    }

    fn advance(&mut self) {
        match self.base.delegate.token_type() {
            Some(kind) if RS_COMMENTS.contains(kind.raw()) => {
                self.base
                    .scan_words_in_token(UsageSearchContext::IN_COMMENTS, false, false);
                self.base.advance_todo_item_counts_in_token();
            }
            Some(IDENTIFIER) => {
                self.base
                    .add_occurrence_in_token(UsageSearchContext::IN_CODE);
                if self.base.delegate.token_text() == "todo" && self.next_token() == Some(EXCL) {
                    self.base.advance_todo_item_counts_in_token();
                }
            }
            _ => {}
        }
        self.base.delegate.advance();
    }

    fn buffer_sequence(&self) -> &'a str {
        self.base.delegate.buffer_sequence()
    }

    fn buffer_end(&self) -> usize {
        self.base.delegate.buffer_end()
    }
}

#[cfg(test)]
mod tests {
    use super::scan_words;

    fn words(text: &str, may_have_escapes: bool) -> Vec<&str> {
        let mut words = Vec::new();
        scan_words(text, 0, text.len(), may_have_escapes, |start, end| {
            words.push(&text[start..end]);
        });
        words
    }

    #[test]
    fn splits_on_non_word_characters() {
        assert_eq!(
            words("// TODO: fix_me, ñandú $x", false),
            ["TODO", "fix_me", "ñandú", "x"]
        );
    }

    #[test]
    fn skips_escaped_characters() {
        assert_eq!(words(r"\ab c", true), ["b", "c"]);
        assert_eq!(words(r"\ab c", false), ["ab", "c"]);
    }

    #[test]
    fn skips_too_long_words() {
        let long = "a".repeat(101);
        assert_eq!(words(&format!("{long} ok"), false), ["ok"]);
    }
}
