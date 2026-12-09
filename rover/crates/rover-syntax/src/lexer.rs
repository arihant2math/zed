pub mod escape_utils;
pub mod lexer_base_ex;
pub mod rs_escapes_lexer;
pub mod rs_highlighting_lexer;
pub mod rs_lexer;
pub mod utils;

pub use self::escape_utils::*;
pub use self::lexer_base_ex::*;
pub use self::rs_escapes_lexer::*;
pub use self::rs_highlighting_lexer::*;
pub use self::rs_lexer::*;
pub use self::utils::*;

use crate::generated::SyntaxKind;

/// A restartable lexer over a string buffer, IntelliJ's `com.intellij.lexer.Lexer`.
///
/// All offsets are byte offsets into the buffer.
pub trait Lexer<'a> {
    type TokenType: Copy + Eq;

    /// Starts lexing `buffer[start_offset..end_offset]` in `initial_state` and positions the
    /// lexer at the first token.
    fn start(
        &mut self,
        buffer: &'a str,
        start_offset: usize,
        end_offset: usize,
        initial_state: u32,
    );

    /// The lexer state at the start of the current token, suitable for restarting.
    fn state(&self) -> u32;

    /// The type of the current token, `None` at the end of the buffer.
    fn token_type(&self) -> Option<Self::TokenType>;

    fn token_start(&self) -> usize;

    fn token_end(&self) -> usize;

    fn advance(&mut self);

    fn buffer_sequence(&self) -> &'a str;

    fn buffer_end(&self) -> usize;

    fn token_text(&self) -> &'a str {
        &self.buffer_sequence()[self.token_start()..self.token_end()]
    }

    fn start_text(&mut self, buffer: &'a str) {
        self.start(buffer, 0, buffer.len(), 0);
    }
}

/// The token types produced by the highlighting and escape lexers: Rust tokens plus the
/// platform's `StringEscapesTokenTypes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TokenType {
    Rust(SyntaxKind),
    ValidStringEscape,
    InvalidCharacterEscape,
    InvalidUnicodeEscape,
}

impl From<SyntaxKind> for TokenType {
    fn from(kind: SyntaxKind) -> TokenType {
        TokenType::Rust(kind)
    }
}

#[cfg(test)]
mod tests;
