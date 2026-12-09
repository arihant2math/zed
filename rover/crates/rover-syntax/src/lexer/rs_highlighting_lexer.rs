//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/lexer/RsHighlightingLexer.kt

use crate::lexer::{
    ESCAPABLE_LITERALS_TOKEN_SET, Lexer, LexerBaseEx, RsEscapesLexer, RsLexer, TokenType,
};

/// The lexer used for syntax highlighting: the Rust lexer with escapable literals further
/// split into escape sequences by an [`RsEscapesLexer`] layer.
#[derive(Debug, Clone, Default)]
pub struct RsHighlightingLexer<'a> {
    base: RsLexer<'a>,
    layer: Option<LexerBaseEx<'a, RsEscapesLexer>>,
}

impl<'a> RsHighlightingLexer<'a> {
    pub fn new(text: &'a str) -> RsHighlightingLexer<'a> {
        let mut lexer = RsHighlightingLexer::default();
        lexer.start_text(text);
        lexer
    }

    fn start_layer(&mut self) {
        self.layer = self
            .base
            .token_type()
            .filter(|kind| ESCAPABLE_LITERALS_TOKEN_SET.contains(kind.raw()))
            .and_then(RsEscapesLexer::of)
            .map(|escapes| {
                let mut layer = escapes.lexer();
                layer.start(
                    self.base.buffer_sequence(),
                    self.base.token_start(),
                    self.base.token_end(),
                    0,
                );
                layer
            });
    }
}

impl<'a> Lexer<'a> for RsHighlightingLexer<'a> {
    type TokenType = TokenType;

    fn start(
        &mut self,
        buffer: &'a str,
        start_offset: usize,
        end_offset: usize,
        initial_state: u32,
    ) {
        self.base
            .start(buffer, start_offset, end_offset, initial_state);
        self.start_layer();
    }

    fn state(&self) -> u32 {
        self.base.state()
    }

    fn token_type(&self) -> Option<TokenType> {
        match &self.layer {
            Some(layer) => layer.token_type(),
            None => self.base.token_type().map(TokenType::Rust),
        }
    }

    fn token_start(&self) -> usize {
        match &self.layer {
            Some(layer) => layer.token_start(),
            None => self.base.token_start(),
        }
    }

    fn token_end(&self) -> usize {
        match &self.layer {
            Some(layer) => layer.token_end(),
            None => self.base.token_end(),
        }
    }

    fn advance(&mut self) {
        if let Some(layer) = &mut self.layer {
            layer.advance();
            if layer.token_type().is_some() {
                return;
            }
        }
        self.base.advance();
        self.start_layer();
    }

    fn buffer_sequence(&self) -> &'a str {
        self.base.buffer_sequence()
    }

    fn buffer_end(&self) -> usize {
        self.base.buffer_end()
    }
}
