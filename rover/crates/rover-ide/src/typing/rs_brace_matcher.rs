//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/RsBraceMatcher.kt

use rover_base::text::TextSize;
use rover_core::psi::rs_file::RsFile;
use rover_syntax::generated::SyntaxKind::{
    self, AND, COLON, COLONCOLON, COMMA, CONST, EQ, EXCL, GT, IDENTIFIER, INTEGER_LITERAL, LBRACE,
    LBRACK, LPAREN, LT, MUL, MUT, PLUS, QUOTE_IDENTIFIER, RBRACE, RBRACK, RPAREN, SELF, SEMICOLON,
    SUPER, UNDERSCORE, WHITE_SPACE,
};
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{RS_COMMENTS, token_set_of};

use crate::typing::utils::HighlighterIterator;

/// A pair of brace token types, IntelliJ's `BracePair`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BracePair {
    pub left_brace_type: SyntaxKind,
    pub right_brace_type: SyntaxKind,
    /// Whether the braces delimit a code structure, like the braces of a block.
    pub is_structural: bool,
}

impl BracePair {
    pub const fn new(
        left_brace_type: SyntaxKind,
        right_brace_type: SyntaxKind,
        is_structural: bool,
    ) -> BracePair {
        BracePair {
            left_brace_type,
            right_brace_type,
            is_structural,
        }
    }
}

const OPEN_BRACES: TokenSet = token_set_of(&[LT, LPAREN, LBRACE, LBRACK]);

/// Tokens that may appear between `<` and `>` of generic arguments without nesting.
pub const UNPAIRED_TYPE_TOKENS: TokenSet = RS_COMMENTS.union(token_set_of(&[
    WHITE_SPACE,
    IDENTIFIER,
    UNDERSCORE,
    SELF,
    SUPER,
    COMMA,
    SEMICOLON,
    QUOTE_IDENTIFIER,
    PLUS,
    COLON,
    EQ,
    COLONCOLON,
    INTEGER_LITERAL,
    AND,
    MUT,
    CONST,
    MUL,
    EXCL,
]));

const PAIRS: [BracePair; 4] = [
    BracePair::new(LBRACE, RBRACE, true),
    BracePair::new(LPAREN, RPAREN, false),
    BracePair::new(LBRACK, RBRACK, false),
    BracePair::new(LT, GT, false),
];

const INSERT_PAIR_BRACE_BEFORE: TokenSet = RS_COMMENTS.union(token_set_of(&[
    WHITE_SPACE,
    SEMICOLON,
    COMMA,
    RPAREN,
    RBRACK,
    RBRACE,
    LBRACE,
]));

/// The plain paired brace matcher of Rust, which treats every `<` and `>` as a brace.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
struct RsBaseBraceMatcher;

impl RsBaseBraceMatcher {
    fn pairs(&self) -> &'static [BracePair] {
        &PAIRS
    }

    fn is_paired_braces_allowed_before_type(
        &self,
        _lbrace_type: SyntaxKind,
        next: Option<SyntaxKind>,
    ) -> bool {
        next.is_some_and(|next| INSERT_PAIR_BRACE_BEFORE.contains(next.raw()))
    }

    fn get_code_construct_start(
        &self,
        _file: Option<&RsFile>,
        opening_brace_offset: TextSize,
    ) -> TextSize {
        opening_brace_offset
    }
}

/// The brace matcher of Rust files, IntelliJ's `PairedBraceMatcherAdapter` over the paired brace
/// matcher of Rust. Unlike other braces, `<` and `>` are only braces when they lexically look
/// like a pair of generic brackets rather than comparison operators.
///
/// The highlighter iterators passed to it always lex Rust text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsBraceMatcher {
    base: RsBaseBraceMatcher,
}

impl RsBraceMatcher {
    pub fn new() -> RsBraceMatcher {
        RsBraceMatcher::default()
    }

    pub fn pairs(&self) -> &'static [BracePair] {
        self.base.pairs()
    }

    pub fn is_paired_braces_allowed_before_type(
        &self,
        lbrace_type: SyntaxKind,
        next: Option<SyntaxKind>,
    ) -> bool {
        self.base
            .is_paired_braces_allowed_before_type(lbrace_type, next)
    }

    pub fn get_code_construct_start(
        &self,
        file: Option<&RsFile>,
        opening_brace_offset: TextSize,
    ) -> TextSize {
        self.base
            .get_code_construct_start(file, opening_brace_offset)
    }

    /// The pair whose left (or right, if `left` is false) brace is the token at `iterator`.
    pub fn find_pair(
        &self,
        left: bool,
        iterator: &HighlighterIterator<'_>,
        _file_text: &str,
    ) -> Option<BracePair> {
        let token_type = iterator.syntax_kind()?;
        self.pairs().iter().copied().find(|pair| {
            token_type
                == if left {
                    pair.left_brace_type
                } else {
                    pair.right_brace_type
                }
        })
    }

    pub fn is_l_brace_token(
        &self,
        iterator: &mut HighlighterIterator<'_>,
        file_text: &str,
    ) -> bool {
        self.is_brace(iterator, file_text, true)
    }

    pub fn is_r_brace_token(
        &self,
        iterator: &mut HighlighterIterator<'_>,
        file_text: &str,
    ) -> bool {
        self.is_brace(iterator, file_text, false)
    }

    pub fn is_structural_brace(
        &self,
        iterator: &HighlighterIterator<'_>,
        _file_text: &str,
    ) -> bool {
        let Some(token_type) = iterator.syntax_kind() else {
            return false;
        };
        self.pairs()
            .iter()
            .find(|pair| token_type == pair.right_brace_type || token_type == pair.left_brace_type)
            .is_some_and(|pair| pair.is_structural)
    }

    pub fn is_pair_braces(&self, token_type: SyntaxKind, token_type2: SyntaxKind) -> bool {
        self.pairs().iter().any(|pair| {
            (token_type == pair.left_brace_type && token_type2 == pair.right_brace_type)
                || (token_type == pair.right_brace_type && token_type2 == pair.left_brace_type)
        })
    }

    pub fn get_opposite_brace_token_type(&self, type_: SyntaxKind) -> Option<SyntaxKind> {
        self.pairs().iter().find_map(|pair| {
            if type_ == pair.right_brace_type {
                Some(pair.left_brace_type)
            } else if type_ == pair.left_brace_type {
                Some(pair.right_brace_type)
            } else {
                None
            }
        })
    }

    /// Whether the token at `iterator` is a left (or right) brace. The iterator is restored to
    /// its position on return.
    fn is_brace(
        &self,
        iterator: &mut HighlighterIterator<'_>,
        file_text: &str,
        left: bool,
    ) -> bool {
        let Some(pair) = self.find_pair(left, iterator, file_text) else {
            return false;
        };
        let brace = pair.left_brace_type;
        // Non angle bracket handled by `RsBaseBraceMatcher`
        if !(brace == LT || brace == GT) {
            return true;
        }

        // Unlike `{}`, `()` and `[]`, `<>` does not always form a brace pair because of
        // comparison operators, and only the lexical structure is available here. Chained
        // comparisons are forbidden in Rust, so run a stack-based brace matching with an early
        // bail out on tokens that are unlikely to appear between a pair of `<>`.
        let mut count = 0;
        let result = Self::match_angle_brackets(iterator, brace, left, &mut count);
        for _ in 0..count {
            if left {
                iterator.retreat();
            } else {
                iterator.advance();
            }
        }
        result
    }

    fn match_angle_brackets(
        iterator: &mut HighlighterIterator<'_>,
        brace: SyntaxKind,
        left: bool,
        count: &mut usize,
    ) -> bool {
        let mut brace_stack = vec![brace];
        let mut prev_is_and = false;
        loop {
            *count += 1;
            if left {
                iterator.advance();
            } else {
                iterator.retreat();
            }
            if iterator.at_end() {
                return false;
            }
            let Some(kind) = iterator.syntax_kind() else {
                if brace_stack.len() == 1 {
                    return false;
                }
                continue;
            };
            let current = Self::mirror_if_reverse(kind, !left);
            if UNPAIRED_TYPE_TOKENS.contains(current.raw()) {
                // `&` `&` is glued to `&&` only in the parser, need to handle them specially
                if prev_is_and && current == AND {
                    return false;
                }
                prev_is_and = current == AND;
                continue;
            }
            // Bail out only on the first nesting level because deeper nesting can be related to
            // a macro call.
            let Some(co) = Self::co_brace(current) else {
                if brace_stack.len() == 1 {
                    return false;
                }
                continue;
            };

            if OPEN_BRACES.contains(current.raw()) {
                brace_stack.push(current);
            } else {
                if brace_stack.pop() != Some(co) {
                    return false;
                }
                if brace_stack.is_empty() {
                    return true;
                }
            }
        }
    }

    fn mirror_if_reverse(b: SyntaxKind, reverse: bool) -> SyntaxKind {
        if !reverse {
            return b;
        }
        Self::co_brace(b).unwrap_or(b)
    }

    fn co_brace(b: SyntaxKind) -> Option<SyntaxKind> {
        match b {
            LT => Some(GT),
            GT => Some(LT),

            LPAREN => Some(RPAREN),
            RPAREN => Some(LPAREN),

            LBRACE => Some(RBRACE),
            RBRACE => Some(LBRACE),

            LBRACK => Some(RBRACK),
            RBRACK => Some(LBRACK),

            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_l_brace(text: &str, offset: u32) -> bool {
        let mut iterator = HighlighterIterator::new(text, TextSize::new(offset));
        let start = iterator.start();
        let result = RsBraceMatcher::new().is_l_brace_token(&mut iterator, text);
        assert_eq!(iterator.start(), start);
        result
    }

    fn is_r_brace(text: &str, offset: u32) -> bool {
        let mut iterator = HighlighterIterator::new(text, TextSize::new(offset));
        let start = iterator.start();
        let result = RsBraceMatcher::new().is_r_brace_token(&mut iterator, text);
        assert_eq!(iterator.start(), start);
        result
    }

    #[test]
    fn angle_brackets_pair() {
        let text = "let a: Vec<Vec<u8>> = x;";
        assert!(is_l_brace(text, 10));
        assert!(is_l_brace(text, 14));
        assert!(is_r_brace(text, 17));
        assert!(is_r_brace(text, 18));
    }

    #[test]
    fn comparison_is_not_a_brace() {
        let text = "if a < b && c > d {}";
        assert!(!is_l_brace(text, 5));
        assert!(!is_r_brace(text, 14));
    }

    #[test]
    fn other_braces_pair_unconditionally() {
        assert!(is_l_brace("fn f() {", 7));
        assert!(is_r_brace("}", 0));
    }
}
