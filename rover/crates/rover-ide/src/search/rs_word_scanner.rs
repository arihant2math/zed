//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/search/RsWordScanner.kt

use rover_base::text::{TextRange, TextSize};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::lexer::{Lexer, RsLexer};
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
        let may_have_file_refs = self.may_have_file_refs_in_literals();
        let mut lexer = RsLexer::new(text);
        while let Some(kind) = lexer.token_type() {
            let raw = kind.raw();
            let (word_kind, file_refs) = if Self::IDENTIFIER_TOKENS.contains(raw) {
                (WordOccurrenceKind::Code, false)
            } else if Self::COMMENT_TOKENS.contains(raw) {
                (WordOccurrenceKind::Comments, false)
            } else if Self::LITERAL_TOKENS.contains(raw) {
                (WordOccurrenceKind::Literals, may_have_file_refs)
            } else {
                (WordOccurrenceKind::Code, false)
            };
            if !strip_words(
                text,
                lexer.token_start(),
                lexer.token_end(),
                word_kind,
                file_refs,
                processor,
            ) {
                return;
            }
            lexer.advance();
        }
    }
}

/// Reports the words in `text[from..to]`. Returns `false` if the processor asked to stop.
fn strip_words(
    text: &str,
    from: usize,
    to: usize,
    kind: WordOccurrenceKind,
    may_have_file_refs: bool,
    processor: &mut dyn FnMut(WordOccurrence) -> bool,
) -> bool {
    let token = &text[from..to];
    let mut chars = token.char_indices().peekable();
    while let Some(&(start, c)) = chars.peek() {
        if !is_word_start(c) && !is_ascii_word_part(c) {
            chars.next();
            continue;
        }
        let mut end = token.len();
        chars.next();
        while let Some(&(index, c)) = chars.peek() {
            if !is_word_part(c) {
                end = index;
                break;
            }
            chars.next();
        }
        let range = TextRange::new(
            TextSize::from((from + start) as u32),
            TextSize::from((from + end) as u32),
        );
        if !processor(WordOccurrence { range, kind }) {
            return false;
        }
        if may_have_file_refs {
            let kind = WordOccurrenceKind::ForeignLanguage;
            if !processor(WordOccurrence { range, kind }) {
                return false;
            }
        }
    }
    true
}

fn is_ascii_word_part(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '$'
}

/// Java's `Character.isJavaIdentifierStart`, which works on UTF-16 code units: characters
/// outside of the basic multilingual plane never start a word.
fn is_word_start(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphabetic() || c == '$' || c == '_';
    }
    u32::from(c) <= 0xFFFF
        && (c.is_alphabetic() || is_currency_symbol(c) || is_connector_punctuation(c))
}

/// Java's `Character.isJavaIdentifierPart`.
fn is_word_part(c: char) -> bool {
    if c.is_ascii() {
        return is_ascii_word_part(c) || c == '_' || is_identifier_ignorable(c);
    }
    u32::from(c) <= 0xFFFF
        && (is_word_start(c)
            || c.is_alphanumeric()
            || unicode_ident::is_xid_continue(c)
            || is_identifier_ignorable(c))
}

fn is_identifier_ignorable(c: char) -> bool {
    matches!(
        c,
        '\u{0}'..='\u{8}'
            | '\u{E}'..='\u{1B}'
            | '\u{7F}'..='\u{9F}'
            | '\u{AD}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{206A}'..='\u{206F}'
            | '\u{FEFF}'
    )
}

fn is_currency_symbol(c: char) -> bool {
    matches!(
        c,
        '\u{A2}'..='\u{A5}'
            | '\u{58F}'
            | '\u{60B}'
            | '\u{9F2}'
            | '\u{9F3}'
            | '\u{9FB}'
            | '\u{AF1}'
            | '\u{BF9}'
            | '\u{E3F}'
            | '\u{17DB}'
            | '\u{20A0}'..='\u{20C0}'
            | '\u{A838}'
            | '\u{FDFC}'
            | '\u{FE69}'
            | '\u{FF04}'
            | '\u{FFE0}'
            | '\u{FFE1}'
            | '\u{FFE5}'
            | '\u{FFE6}'
    )
}

fn is_connector_punctuation(c: char) -> bool {
    matches!(
        c,
        '_' | '\u{203F}' | '\u{2040}' | '\u{2054}' | '\u{FE33}' | '\u{FE34}' | '\u{FE4D}'
            ..='\u{FE4F}' | '\u{FF3F}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<(String, WordOccurrenceKind)> {
        let mut result = Vec::new();
        RsWordScanner::new().process_words(text, &mut |occurrence| {
            result.push((
                occurrence.range.substring(text).to_string(),
                occurrence.kind,
            ));
            true
        });
        result
    }

    #[test]
    fn code_comments_and_literals() {
        use WordOccurrenceKind::*;
        let found = words("fn foo_1() { /* a b */ \"x y\" }");
        assert_eq!(
            found,
            vec![
                ("fn".to_string(), Code),
                ("foo_1".to_string(), Code),
                ("a".to_string(), Comments),
                ("b".to_string(), Comments),
                ("x".to_string(), Literals),
                ("x".to_string(), ForeignLanguage),
                ("y".to_string(), Literals),
                ("y".to_string(), ForeignLanguage),
            ]
        );
    }

    #[test]
    fn stops_when_processor_returns_false() {
        let mut count = 0;
        RsWordScanner::new().process_words("a b c", &mut |_| {
            count += 1;
            count < 2
        });
        assert_eq!(count, 2);
    }
}
