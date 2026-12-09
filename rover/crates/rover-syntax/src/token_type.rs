//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsTokenType.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsCompositeElementType.kt
//!
//! Rust token and element types are the variants of [`SyntaxKind`]; this module holds the
//! token sets classifying them.

use crate::generated::SyntaxKind::{self, *};
use crate::token_set::TokenSet;

pub const fn token_set_of(kinds: &[SyntaxKind]) -> TokenSet {
    let mut set = TokenSet::EMPTY;
    let mut index = 0;
    while index < kinds.len() {
        set = set.with(kinds[index].raw());
        index += 1;
    }
    set
}

pub const RS_KEYWORDS: TokenSet = token_set_of(&[
    AS, ASYNC, AUTO, //
    BOX, BREAK, //
    CONST, CONTINUE, CRATE, CSELF, //
    DEFAULT, DYN, //
    ELSE, ENUM, EXTERN, //
    FN, FOR, //
    IF, IMPL, IN,       //
    MACRO_KW, //
    LET, LOOP, //
    MATCH, MOD, MOVE, MUT, //
    PUB, //
    RAW, REF, RETURN, //
    SELF, STATIC, STRUCT, SUPER, //
    TRAIT, TYPE_KW, //
    UNION, UNSAFE, USE, //
    WHERE, WHILE, //
    YIELD,
]);

pub const RS_OPERATORS: TokenSet = token_set_of(&[
    AND, ANDEQ, ARROW, FAT_ARROW, SHA, COLON, COLONCOLON, COMMA, DIV, DIVEQ, DOT, DOTDOT,
    DOTDOTDOT, DOTDOTEQ, EQ, EQEQ, EXCL, EXCLEQ, GT, LT, MINUS, MINUSEQ, MUL, MULEQ, OR, OREQ,
    PLUS, PLUSEQ, REM, REMEQ, SEMICOLON, XOR, XOREQ, Q, AT, DOLLAR, GTGTEQ, GTGT, GTEQ, LTLTEQ,
    LTLT, LTEQ, OROR, ANDAND,
]);

pub const RS_BINARY_OPS: TokenSet = token_set_of(&[
    AND, ANDEQ, ANDAND, //
    DIV, DIVEQ, //
    EQ, EQEQ, EXCLEQ, //
    GT, GTGT, GTEQ, GTGTEQ, //
    LT, LTLT, LTEQ, LTLTEQ, //
    MINUS, MINUSEQ, MUL, MULEQ, //
    OR, OREQ, OROR, //
    PLUS, PLUSEQ, //
    REM, REMEQ, //
    XOR, XOREQ,
]);

pub const RS_INNER_DOC_COMMENTS: TokenSet =
    token_set_of(&[INNER_BLOCK_DOC_COMMENT, INNER_EOL_DOC_COMMENT]);

pub const RS_OUTER_DOC_COMMENTS: TokenSet =
    token_set_of(&[OUTER_BLOCK_DOC_COMMENT, OUTER_EOL_DOC_COMMENT]);

pub const RS_DOC_COMMENTS: TokenSet = RS_INNER_DOC_COMMENTS.union(RS_OUTER_DOC_COMMENTS);

pub const RS_REGULAR_COMMENTS: TokenSet = token_set_of(&[BLOCK_COMMENT, EOL_COMMENT]);

pub const RS_COMMENTS: TokenSet = RS_REGULAR_COMMENTS.union(RS_DOC_COMMENTS);

pub const RS_BLOCK_COMMENTS: TokenSet = token_set_of(&[
    BLOCK_COMMENT,
    INNER_BLOCK_DOC_COMMENT,
    OUTER_BLOCK_DOC_COMMENT,
]);

pub const RS_STRING_LITERALS: TokenSet = token_set_of(&[STRING_LITERAL, BYTE_STRING_LITERAL]);

pub const RS_RAW_LITERALS: TokenSet = token_set_of(&[
    RAW_STRING_LITERAL,
    RAW_BYTE_STRING_LITERAL,
    RAW_CSTRING_LITERAL,
]);

pub const RS_BYTE_STRING_LITERALS: TokenSet =
    token_set_of(&[BYTE_STRING_LITERAL, RAW_BYTE_STRING_LITERAL]);

pub const RS_CSTRING_LITERALS: TokenSet = token_set_of(&[CSTRING_LITERAL, RAW_CSTRING_LITERAL]);

pub const RS_ALL_STRING_LITERALS: TokenSet = token_set_of(&[
    STRING_LITERAL,
    BYTE_STRING_LITERAL,
    CSTRING_LITERAL,
    RAW_STRING_LITERAL,
    RAW_BYTE_STRING_LITERAL,
    RAW_CSTRING_LITERAL,
]);

pub const RS_LITERALS: TokenSet = token_set_of(&[
    STRING_LITERAL,
    BYTE_STRING_LITERAL,
    CSTRING_LITERAL,
    RAW_STRING_LITERAL,
    RAW_BYTE_STRING_LITERAL,
    RAW_CSTRING_LITERAL,
    CHAR_LITERAL,
    BYTE_LITERAL,
    INTEGER_LITERAL,
    FLOAT_LITERAL,
    BOOL_LITERAL,
]);

pub const RS_CONTEXTUAL_KEYWORDS: TokenSet = token_set_of(&[DEFAULT, UNION, AUTO, DYN, RAW]);

pub const RS_EDITION_2018_KEYWORDS: TokenSet = token_set_of(&[ASYNC, TRY]);

pub const RS_LIST_OPEN_SYMBOLS: TokenSet = token_set_of(&[LPAREN, LT]);

pub const RS_LIST_CLOSE_SYMBOLS: TokenSet = token_set_of(&[RPAREN, GT]);

pub const RS_BLOCK_LIKE_EXPRESSIONS: TokenSet = token_set_of(&[
    WHILE_EXPR, IF_EXPR, FOR_EXPR, LOOP_EXPR, MATCH_EXPR, BLOCK_EXPR,
]);

/// The element types of `RsItemElement`s.
pub const RS_ITEMS: TokenSet = token_set_of(&[
    CONSTANT,
    ENUM_ITEM,
    EXTERN_CRATE_ITEM,
    FOREIGN_MOD_ITEM,
    FUNCTION,
    IMPL_ITEM,
    MACRO_2,
    MOD_DECL_ITEM,
    MOD_ITEM,
    STRUCT_ITEM,
    TRAIT_ALIAS,
    TRAIT_ITEM,
    TYPE_ALIAS,
    USE_ITEM,
]);

/// The element types of `RsTypeReference`s.
pub const RS_TYPES: TokenSet = token_set_of(&[
    ARRAY_TYPE,
    REF_LIKE_TYPE,
    FN_POINTER_TYPE,
    TUPLE_TYPE,
    PAREN_TYPE,
    TRAIT_TYPE,
    UNIT_TYPE,
    NEVER_TYPE,
    INFER_TYPE,
    PATH_TYPE,
    MACRO_TYPE,
    FOR_IN_TYPE,
]);

pub const RS_MOD_OR_FILE: TokenSet = token_set_of(&[MOD_ITEM, FILE]);

/// Some tokens that treated as keywords by our lexer, but rustc's macro parser treats them as
/// identifiers.
pub const RS_IDENTIFIER_TOKENS: TokenSet =
    token_set_of(&[IDENTIFIER, BOOL_LITERAL]).union(RS_KEYWORDS);

impl SyntaxKind {
    /// Whether the kind is a composite element type (IntelliJ's `RsElementType`), as opposed
    /// to a token.
    pub const fn is_composite(self) -> bool {
        !self.is_token() && !matches!(self, ERROR | EOF | DUMMY_BLOCK)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_token_sets() {
        assert!(RS_KEYWORDS.contains(FN.raw()));
        assert!(RS_KEYWORDS.contains(UNION.raw()));
        assert!(!RS_KEYWORDS.contains(IDENTIFIER.raw()));
        assert!(RS_COMMENTS.contains(OUTER_EOL_DOC_COMMENT.raw()));
        assert!(RS_COMMENTS.contains(BLOCK_COMMENT.raw()));
        assert!(!RS_REGULAR_COMMENTS.contains(INNER_BLOCK_DOC_COMMENT.raw()));
        assert_eq!(RS_DOC_COMMENTS.len(), 4);
        assert!(RS_LITERALS.contains(FLOAT_LITERAL.raw()));
        assert!(RS_IDENTIFIER_TOKENS.contains(BOOL_LITERAL.raw()));
        assert!(RS_IDENTIFIER_TOKENS.contains(MATCH.raw()));
        assert!(RS_BLOCK_LIKE_EXPRESSIONS.contains(MATCH_EXPR.raw()));
        assert!(RS_MOD_OR_FILE.contains(FILE.raw()));
        assert_eq!(RS_ITEMS.len(), 14);
        assert_eq!(RS_TYPES.len(), 12);
        assert!(FUNCTION.is_composite());
        assert!(!IDENTIFIER.is_composite());
        assert!(!ERROR.is_composite());
    }
}
