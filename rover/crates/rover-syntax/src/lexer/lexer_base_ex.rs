//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/lexer/LexerBaseEx.kt

use crate::lexer::Lexer;

/// The token logic of a [`LexerBaseEx`].
pub trait LexerBaseExImpl {
    type TokenType: Copy + Eq;

    /// Determines the type of the token `buffer[token_start..token_end]`.
    fn determine_token_type(
        &self,
        buffer: &str,
        token_start: usize,
        token_end: usize,
    ) -> Option<Self::TokenType>;

    /// Finds the end offset of the token starting at `start`.
    fn locate_token(&self, buffer: &str, start: usize, buffer_end: usize) -> usize;
}

/// Small utility to ease implementing a [`Lexer`] from a token locator.
#[derive(Debug, Clone)]
pub struct LexerBaseEx<'a, T: LexerBaseExImpl> {
    imp: T,
    state: u32,
    token_start: usize,
    token_end: usize,
    buffer: &'a str,
    buffer_end: usize,
    token_type: Option<T::TokenType>,
}

impl<'a, T: LexerBaseExImpl> LexerBaseEx<'a, T> {
    pub fn new(imp: T) -> LexerBaseEx<'a, T> {
        LexerBaseEx {
            imp,
            state: 0,
            token_start: 0,
            token_end: 0,
            buffer: "",
            buffer_end: 0,
            token_type: None,
        }
    }

    pub fn imp(&self) -> &T {
        &self.imp
    }
}

impl<'a, T: LexerBaseExImpl> Lexer<'a> for LexerBaseEx<'a, T> {
    type TokenType = T::TokenType;

    fn start(
        &mut self,
        buffer: &'a str,
        start_offset: usize,
        end_offset: usize,
        initial_state: u32,
    ) {
        self.buffer = buffer;
        self.buffer_end = end_offset;
        self.state = initial_state;
        self.token_end = start_offset;
        self.advance();
    }

    fn state(&self) -> u32 {
        self.state
    }

    fn token_type(&self) -> Option<T::TokenType> {
        self.token_type
    }

    fn token_start(&self) -> usize {
        self.token_start
    }

    fn token_end(&self) -> usize {
        self.token_end
    }

    fn advance(&mut self) {
        self.token_start = self.token_end;
        self.token_end = self
            .imp
            .locate_token(self.buffer, self.token_start, self.buffer_end);
        self.token_type =
            self.imp
                .determine_token_type(self.buffer, self.token_start, self.token_end);
    }

    fn buffer_sequence(&self) -> &'a str {
        self.buffer
    }

    fn buffer_end(&self) -> usize {
        self.buffer_end
    }
}
