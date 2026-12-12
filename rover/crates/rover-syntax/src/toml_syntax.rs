//! Lossless TOML syntax trees for `Cargo.toml` and other manifests, mirroring the
//! `org.toml.lang.psi` API used by intellij-rust.

mod ast;
mod factory;
mod lexer;
mod parser;
#[cfg(test)]
mod tests;

use rover_base::ids::FileId;
use rover_base::text::TextRange;
use smol_str::SmolStr;

use crate::ast_traits::AstNode;
use crate::green::{GreenNode, RawSyntaxKind};
use crate::red::{SyntaxNode, TreeOrigin};
use crate::token_set::TokenSet;

use self::TomlSyntaxKind::*;

pub use self::ast::*;
pub use self::factory::TomlPsiFactory;

/// The kinds of TOML tokens and nodes. They share the [`RawSyntaxKind`] space with the Rust
/// `SyntaxKind`, so a raw kind must only be interpreted with the language of its tree.
#[allow(non_camel_case_types, clippy::upper_case_acronyms)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u16)]
pub enum TomlSyntaxKind {
    WHITESPACE,
    NEWLINE,
    COMMENT,
    BARE_KEY,
    BASIC_STRING,
    MULTILINE_BASIC_STRING,
    LITERAL_STRING,
    MULTILINE_LITERAL_STRING,
    INTEGER,
    FLOAT,
    BOOLEAN,
    DATE_TIME,
    /// `=`
    EQ,
    /// `.`
    DOT,
    /// `,`
    COMMA,
    /// `[`
    L_BRACKET,
    /// `]`
    R_BRACKET,
    /// `[[`
    DOUBLE_L_BRACKET,
    /// `]]`
    DOUBLE_R_BRACKET,
    /// `{`
    L_CURLY,
    /// `}`
    R_CURLY,
    /// A bad character token, or an error node carrying a message.
    ERROR,
    /// The end of input. Never part of a tree.
    EOF,

    TOML_FILE,
    TOML_TABLE,
    TOML_ARRAY_TABLE,
    TOML_TABLE_HEADER,
    TOML_KEY_VALUE,
    TOML_KEY,
    TOML_KEY_SEGMENT,
    TOML_LITERAL,
    TOML_ARRAY,
    TOML_INLINE_TABLE,
}

impl TomlSyntaxKind {
    const ALL: [TomlSyntaxKind; 33] = [
        WHITESPACE,
        NEWLINE,
        COMMENT,
        BARE_KEY,
        BASIC_STRING,
        MULTILINE_BASIC_STRING,
        LITERAL_STRING,
        MULTILINE_LITERAL_STRING,
        INTEGER,
        FLOAT,
        BOOLEAN,
        DATE_TIME,
        EQ,
        DOT,
        COMMA,
        L_BRACKET,
        R_BRACKET,
        DOUBLE_L_BRACKET,
        DOUBLE_R_BRACKET,
        L_CURLY,
        R_CURLY,
        ERROR,
        EOF,
        TOML_FILE,
        TOML_TABLE,
        TOML_ARRAY_TABLE,
        TOML_TABLE_HEADER,
        TOML_KEY_VALUE,
        TOML_KEY,
        TOML_KEY_SEGMENT,
        TOML_LITERAL,
        TOML_ARRAY,
        TOML_INLINE_TABLE,
    ];

    pub const fn raw(self) -> RawSyntaxKind {
        RawSyntaxKind::new(self as u16)
    }

    pub fn from_raw(raw: RawSyntaxKind) -> Option<TomlSyntaxKind> {
        TomlSyntaxKind::ALL.get(usize::from(raw.raw())).copied()
    }

    pub fn is_trivia(self) -> bool {
        TOML_TRIVIA.contains(self.raw())
    }
}

impl From<TomlSyntaxKind> for RawSyntaxKind {
    fn from(kind: TomlSyntaxKind) -> RawSyntaxKind {
        kind.raw()
    }
}

impl PartialEq<TomlSyntaxKind> for RawSyntaxKind {
    fn eq(&self, other: &TomlSyntaxKind) -> bool {
        *self == other.raw()
    }
}

pub(crate) const TOML_TRIVIA: TokenSet =
    TokenSet::new(&[WHITESPACE.raw(), NEWLINE.raw(), COMMENT.raw()]);

pub const TOML_STRING_LITERALS: TokenSet = TokenSet::new(&[
    BASIC_STRING.raw(),
    MULTILINE_BASIC_STRING.raw(),
    LITERAL_STRING.raw(),
    MULTILINE_LITERAL_STRING.raw(),
]);

pub const TOML_LITERALS: TokenSet = TOML_STRING_LITERALS.union(TokenSet::new(&[
    INTEGER.raw(),
    FLOAT.raw(),
    BOOLEAN.raw(),
    DATE_TIME.raw(),
]));

/// The tokens a key segment can consist of.
pub const TOML_KEY_SEGMENT_TOKENS: TokenSet =
    TokenSet::new(&[BARE_KEY.raw(), BASIC_STRING.raw(), LITERAL_STRING.raw()]);

/// Renders a raw kind of a TOML tree, e.g. for [`SyntaxNode::debug_dump`].
pub fn toml_kind_name(raw: RawSyntaxKind) -> String {
    match TomlSyntaxKind::from_raw(raw) {
        Some(kind) => format!("{kind:?}"),
        None => format!("{raw:?}"),
    }
}

/// Parses `text` into the green tree of a [`TomlSyntaxKind::TOML_FILE`] node.
pub fn parse_toml(text: &str) -> GreenNode {
    parser::parse(text)
}

/// Parses the contents of the TOML file `file_id`.
pub fn parse_toml_file(text: &str, file_id: FileId) -> TomlFile {
    let root = SyntaxNode::new_root(parse_toml(text), TreeOrigin::Physical(file_id));
    TomlFile::cast(root).expect("invariant: the TOML parser always produces a TOML_FILE root")
}

/// A syntax error found by the TOML parser.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TomlSyntaxError {
    pub message: SmolStr,
    pub range: TextRange,
}
