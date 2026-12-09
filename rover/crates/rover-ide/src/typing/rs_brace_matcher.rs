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
        file_text: &str,
    ) -> Option<BracePair> {
        todo!()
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

    pub fn is_structural_brace(&self, iterator: &HighlighterIterator<'_>, file_text: &str) -> bool {
        todo!()
    }

    pub fn is_pair_braces(&self, token_type: SyntaxKind, token_type2: SyntaxKind) -> bool {
        todo!()
    }

    pub fn get_opposite_brace_token_type(&self, type_: SyntaxKind) -> Option<SyntaxKind> {
        todo!()
    }

    /// Whether the token at `iterator` is a left (or right) brace. The iterator is restored to
    /// its position on return.
    fn is_brace(
        &self,
        iterator: &mut HighlighterIterator<'_>,
        file_text: &str,
        left: bool,
    ) -> bool {
        todo!()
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
