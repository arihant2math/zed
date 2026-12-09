//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/search/RsWordScanner.kt

use rover_base::text::TextRange;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::parser::LEXER_VERSION;
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{RS_ALL_STRING_LITERALS, RS_COMMENTS, token_set_of};

/// The context a word occurs in, IntelliJ's `WordOccurrence.Kind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WordOccurrenceKind {
    Code,
    Comments,
    Literals,
    ForeignLanguage,
}

/// A word found in a file, IntelliJ's `WordOccurrence`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WordOccurrence {
    pub range: TextRange,
    pub kind: WordOccurrenceKind,
}

/// Splits Rust files into the words the word index is built from: identifiers in code, and the
/// words of comments and string literals.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsWordScanner;

impl RsWordScanner {
    const VERSION: u32 = 1;

    pub const IDENTIFIER_TOKENS: TokenSet = token_set_of(&[SyntaxKind::IDENTIFIER]);
    pub const COMMENT_TOKENS: TokenSet = RS_COMMENTS;
    pub const LITERAL_TOKENS: TokenSet = RS_ALL_STRING_LITERALS;

    pub fn new() -> RsWordScanner {
        RsWordScanner
    }

    /// Whether string literals may contain file references, which makes language injections
    /// into Rust string literals possible.
    pub fn may_have_file_refs_in_literals(&self) -> bool {
        true
    }

    pub fn version(&self) -> u32 {
        LEXER_VERSION + Self::VERSION
    }

    /// Calls `processor` for every word occurrence in `text`, in order, until it returns
    /// `false`.
    pub fn process_words(&self, text: &str, processor: &mut dyn FnMut(WordOccurrence) -> bool) {
        todo!()
    }
}
