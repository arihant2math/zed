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
        todo!()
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
        self.consumer.inc_todo_occurrences(self.delegate.token_text());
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
        let (start, end, state) = (delegate.token_start(), delegate.buffer_end(), delegate.state());
        delegate.advance();
        let token_type = delegate.token_type();
        delegate.start(buffer, start, end, state);
        token_type
    }
}

impl<'a> Lexer<'a> for RsFilterLexer<'a> {
    type TokenType = SyntaxKind;

    fn start(&mut self, buffer: &'a str, start_offset: usize, end_offset: usize, initial_state: u32) {
        self.base.delegate.start(buffer, start_offset, end_offset, initial_state);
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
                self.base.add_occurrence_in_token(UsageSearchContext::IN_CODE);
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
