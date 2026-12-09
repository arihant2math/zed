use crate::green::{GreenNode, GreenNodeBuilder};
use crate::token_set::TokenSet;

use super::TomlSyntaxKind::{self, *};
use super::lexer::{LexMode, lex_token, lex_trivia};
use super::{TOML_KEY_SEGMENT_TOKENS, TOML_LITERALS};

const ARRAY_VALUE_END: TokenSet = TokenSet::new(&[COMMA.raw(), R_BRACKET.raw(), R_CURLY.raw()]);
const INLINE_TABLE_VALUE_END: TokenSet =
    TokenSet::new(&[COMMA.raw(), R_CURLY.raw(), R_BRACKET.raw()]);

/// Parses a whole TOML document. Never fails: malformed input ends up in `ERROR` nodes.
pub(super) fn parse(text: &str) -> GreenNode {
    let mut parser = Parser::new(text);
    parser.builder.start_node(TOML_FILE.raw());
    parser.file();
    parser.skip_trivia();
    parser.flush_trivia();
    parser.builder.finish_node();
    parser
        .builder
        .finish()
        .expect("invariant: the parser builds exactly one root node")
}

/// A recursive-descent parser writing straight into a [`GreenNodeBuilder`].
///
/// Trivia is buffered until the next token or node start, so nodes never begin or end with
/// whitespace or comments and trailing trivia attaches to the enclosing node, like IntelliJ's
/// default edge binders do.
struct Parser<'t> {
    text: &'t str,
    builder: GreenNodeBuilder,
    /// The end of the text already pushed to the builder.
    emitted: usize,
    /// Trivia lexed after `emitted` but not pushed to the builder yet.
    pending_trivia: Vec<(TomlSyntaxKind, usize)>,
    /// The end of `pending_trivia`, i.e. the start of the next token.
    cursor: usize,
    /// The end of the last token, or `None` at the start of the file.
    last_token_end: Option<usize>,
    lookahead: Option<(usize, LexMode, TomlSyntaxKind, usize)>,
}

impl<'t> Parser<'t> {
    fn new(text: &'t str) -> Parser<'t> {
        Parser {
            text,
            builder: GreenNodeBuilder::new(),
            emitted: 0,
            pending_trivia: Vec::new(),
            cursor: 0,
            last_token_end: None,
            lookahead: None,
        }
    }

    fn file(&mut self) {
        loop {
            match self.current(LexMode::Header) {
                EOF => break,
                L_BRACKET => self.table(TOML_TABLE, false),
                DOUBLE_L_BRACKET => self.table(TOML_ARRAY_TABLE, true),
                _ => self.entry_line(),
            }
        }
    }

    fn table(&mut self, kind: TomlSyntaxKind, is_array_table: bool) {
        self.start(kind);
        self.table_header(is_array_table);
        self.line_end();
        while !matches!(
            self.current(LexMode::Header),
            EOF | L_BRACKET | DOUBLE_L_BRACKET
        ) {
            self.entry_line();
        }
        self.finish();
    }

    fn table_header(&mut self, is_array_table: bool) {
        self.start(TOML_TABLE_HEADER);
        self.bump(LexMode::Header);
        if self.at_key_on_same_line() {
            self.key();
        } else {
            self.error("expected a key");
        }
        let (close_mode, close, message) = if is_array_table {
            (LexMode::Header, DOUBLE_R_BRACKET, "expected `]]`")
        } else {
            (LexMode::Key, R_BRACKET, "expected `]`")
        };
        if self.current(close_mode) == close && !self.newline_before() {
            self.bump(close_mode);
        } else {
            self.error(message);
        }
        self.finish();
    }

    fn entry_line(&mut self) {
        if TOML_KEY_SEGMENT_TOKENS.contains(self.current(LexMode::Key).raw()) {
            self.key_value(TokenSet::EMPTY, true);
        } else {
            self.error_line("expected a key or a table header");
        }
    }

    fn line_end(&mut self) {
        if !self.at_eof() && !self.newline_before() {
            self.error_line("expected a newline");
        }
    }

    /// Wraps the rest of the current line, but at least one token, into an error node.
    fn error_line(&mut self, message: &str) {
        self.start_error(message);
        self.bump(LexMode::Value);
        while !self.at_eof() && !self.newline_before() {
            self.bump(LexMode::Value);
        }
        self.finish();
    }

    /// Parses `key = value`, followed by the rest of the line when `until_line_end` is set. The
    /// current token must start a key. Returns whether the value is missing because the next
    /// key follows right after the `=`, which is how a new entry of an inline table starts.
    fn key_value(&mut self, value_end: TokenSet, until_line_end: bool) -> bool {
        let mut next_key_follows = false;
        self.start(TOML_KEY_VALUE);
        self.key();
        if self.current(LexMode::Key) == EQ && !self.newline_before() {
            self.bump(LexMode::Key);
            next_key_follows = !until_line_end
                && !self.at_eof()
                && !self.newline_before()
                && self.current(LexMode::Value) == BARE_KEY;
            if self.at_eof() || self.newline_before() || next_key_follows {
                self.error("expected a value");
            } else {
                self.value(value_end);
            }
        } else {
            self.error("expected `=`");
            if self.at_value_on_same_line() {
                self.value(value_end);
            }
        }
        if until_line_end {
            self.line_end();
        }
        self.finish();
        next_key_follows
    }

    /// Parses a possibly dotted key. The current token must start a key segment.
    fn key(&mut self) {
        self.start(TOML_KEY);
        self.key_segment();
        while self.current(LexMode::Key) == DOT && !self.newline_before() {
            self.bump(LexMode::Key);
            if self.at_key_on_same_line() {
                self.key_segment();
            } else {
                self.error("expected a key");
                break;
            }
        }
        self.finish();
    }

    fn key_segment(&mut self) {
        self.start(TOML_KEY_SEGMENT);
        self.bump(LexMode::Key);
        self.finish();
    }

    fn at_value_on_same_line(&mut self) -> bool {
        let kind = self.current(LexMode::Value);
        (TOML_LITERALS.contains(kind.raw()) || matches!(kind, L_BRACKET | L_CURLY))
            && !self.newline_before()
    }

    fn at_key_on_same_line(&mut self) -> bool {
        TOML_KEY_SEGMENT_TOKENS.contains(self.current(LexMode::Key).raw()) && !self.newline_before()
    }

    /// Parses a value. Tokens in `end` terminate the enclosing construct and are left alone
    /// when the value is missing.
    fn value(&mut self, end: TokenSet) {
        match self.current(LexMode::Value) {
            kind if TOML_LITERALS.contains(kind.raw()) => {
                self.start(TOML_LITERAL);
                self.bump(LexMode::Value);
                self.finish();
            }
            L_BRACKET => self.array(),
            L_CURLY => self.inline_table(),
            kind if kind == EOF || end.contains(kind.raw()) => self.error("expected a value"),
            _ => self.error_bump("expected a value", LexMode::Value),
        }
    }

    fn array(&mut self) {
        self.start(TOML_ARRAY);
        self.bump(LexMode::Value);
        loop {
            match self.current(LexMode::Value) {
                R_BRACKET => {
                    self.bump(LexMode::Value);
                    break;
                }
                EOF | R_CURLY => {
                    self.error("expected `]`");
                    break;
                }
                _ if self.at_key_value_on_new_line() => {
                    self.error("expected `]`");
                    break;
                }
                COMMA => {
                    self.error_bump("expected a value", LexMode::Value);
                    continue;
                }
                _ => self.value(ARRAY_VALUE_END),
            }
            match self.current(LexMode::Value) {
                COMMA => self.bump(LexMode::Value),
                EOF | R_BRACKET | R_CURLY => {}
                _ if self.at_key_value_on_new_line() => {}
                _ => self.error("expected `,` or `]`"),
            }
        }
        self.finish();
    }

    fn inline_table(&mut self) {
        self.start(TOML_INLINE_TABLE);
        self.bump(LexMode::Value);
        let mut after_separator = true;
        loop {
            match self.current(LexMode::Key) {
                R_CURLY => {
                    self.bump(LexMode::Key);
                    break;
                }
                L_BRACKET if self.newline_before() => {
                    self.error("expected `}`");
                    break;
                }
                _ if self.at_eof() || (self.newline_before() && !after_separator) => {
                    self.error("expected `}`");
                    break;
                }
                R_BRACKET => {
                    self.error("expected `}`");
                    break;
                }
                kind if TOML_KEY_SEGMENT_TOKENS.contains(kind.raw()) => {
                    if self.key_value(INLINE_TABLE_VALUE_END, false) {
                        after_separator = true;
                        continue;
                    }
                }
                _ => {
                    self.error_bump("expected a key", LexMode::Key);
                    continue;
                }
            }
            after_separator = false;
            match self.current(LexMode::Key) {
                COMMA => {
                    self.bump(LexMode::Key);
                    after_separator = true;
                }
                EOF | R_CURLY | R_BRACKET => {}
                _ if self.newline_before() => {}
                _ => self.error("expected `,` or `}`"),
            }
        }
        self.finish();
    }

    /// Whether the next token starts a line of the form `key =`. Used to stop at the next
    /// entry when an array is not closed.
    fn at_key_value_on_new_line(&mut self) -> bool {
        if !self.newline_before() {
            return false;
        }
        let mut offset = self.cursor;
        loop {
            let (kind, len) = lex_token(&self.text[offset..], LexMode::Key);
            if !TOML_KEY_SEGMENT_TOKENS.contains(kind.raw()) {
                return false;
            }
            offset = self.skip_whitespace(offset + len);
            match lex_token(&self.text[offset..], LexMode::Key) {
                (EQ, _) => return true,
                (DOT, len) => offset = self.skip_whitespace(offset + len),
                _ => return false,
            }
        }
    }

    fn skip_whitespace(&self, mut offset: usize) -> usize {
        while let Some((WHITESPACE, len)) = lex_trivia(&self.text[offset..]) {
            offset += len;
        }
        offset
    }

    fn current(&mut self, mode: LexMode) -> TomlSyntaxKind {
        self.lex(mode).0
    }

    fn lex(&mut self, mode: LexMode) -> (TomlSyntaxKind, usize) {
        self.skip_trivia();
        if let Some((offset, cached_mode, kind, len)) = self.lookahead
            && offset == self.cursor
            && cached_mode == mode
        {
            return (kind, len);
        }
        let (kind, len) = lex_token(&self.text[self.cursor..], mode);
        self.lookahead = Some((self.cursor, mode, kind, len));
        (kind, len)
    }

    fn at_eof(&mut self) -> bool {
        self.current(LexMode::Key) == EOF
    }

    /// Whether a line break separates the next token from the previous one. True at the
    /// start of the file.
    fn newline_before(&mut self) -> bool {
        self.skip_trivia();
        match self.last_token_end {
            Some(end) => self.text[end..self.cursor].contains('\n'),
            None => true,
        }
    }

    fn skip_trivia(&mut self) {
        while let Some((kind, len)) = lex_trivia(&self.text[self.cursor..]) {
            self.pending_trivia.push((kind, len));
            self.cursor += len;
        }
    }

    fn flush_trivia(&mut self) {
        for (kind, len) in self.pending_trivia.drain(..) {
            let end = self.emitted + len;
            self.builder
                .token(kind.raw(), &self.text[self.emitted..end]);
            self.emitted = end;
        }
    }

    fn bump(&mut self, mode: LexMode) {
        let (kind, len) = self.lex(mode);
        if len == 0 {
            return;
        }
        self.flush_trivia();
        let end = self.cursor + len;
        self.builder.token(kind.raw(), &self.text[self.cursor..end]);
        self.cursor = end;
        self.emitted = end;
        self.last_token_end = Some(end);
    }

    fn start(&mut self, kind: TomlSyntaxKind) {
        self.skip_trivia();
        self.flush_trivia();
        self.builder.start_node(kind.raw());
    }

    fn start_error(&mut self, message: &str) {
        self.skip_trivia();
        self.flush_trivia();
        self.builder.start_error_node(ERROR.raw(), message);
    }

    fn finish(&mut self) {
        self.builder.finish_node();
    }

    /// Reports a missing element with an empty error node before any pending trivia.
    fn error(&mut self, message: &str) {
        self.builder.start_error_node(ERROR.raw(), message);
        self.builder.finish_node();
    }

    fn error_bump(&mut self, message: &str, mode: LexMode) {
        self.start_error(message);
        self.bump(mode);
        self.finish();
    }
}
