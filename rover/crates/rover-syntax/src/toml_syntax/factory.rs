use crate::ast_traits::AstNode;
use crate::red::{SyntaxNode, SyntaxToken};

use super::TomlSyntaxKind::{self, NEWLINE, WHITESPACE};
use super::{
    TomlArray, TomlFile, TomlInlineTable, TomlKey, TomlKeySegment, TomlKeyValue, TomlLiteral,
    TomlTable, TomlTableHeader, parse_toml,
};

/// Builds detached TOML elements from text, for insertion with a `SyntaxEditor`. The element
/// constructors return `None` if the text does not produce the requested element.
pub struct TomlPsiFactory;

impl TomlPsiFactory {
    pub fn create_file(text: &str) -> TomlFile {
        TomlFile::cast(SyntaxNode::new_detached(parse_toml(text)))
            .expect("invariant: the TOML parser always produces a TOML_FILE root")
    }

    fn create_from_text<N: AstNode>(text: &str) -> Option<N> {
        Self::create_file(text)
            .syntax()
            .descendants()
            .find_map(N::cast)
    }

    pub fn create_newline() -> Option<SyntaxToken> {
        Self::create_whitespace("\n")
    }

    /// A single whitespace or newline token consisting of `whitespace`.
    pub fn create_whitespace(whitespace: &str) -> Option<SyntaxToken> {
        let token = Self::create_file(whitespace).syntax().first_token()?;
        let kind = TomlSyntaxKind::from_raw(token.kind())?;
        (token.text() == whitespace && matches!(kind, WHITESPACE | NEWLINE)).then_some(token)
    }

    /// `value` must be a complete literal, so strings must include their quotes.
    pub fn create_literal(value: &str) -> Option<TomlLiteral> {
        Self::create_from_text(&format!("dummy = {value}"))
    }

    pub fn create_key_segment(key: &str) -> Option<TomlKeySegment> {
        Self::create_from_text(&format!("{key} = \"dummy\""))
    }

    pub fn create_key(key: &str) -> Option<TomlKey> {
        Self::create_from_text(&format!("{key} = \"dummy\""))
    }

    pub fn create_key_value(text: &str) -> Option<TomlKeyValue> {
        Self::create_from_text(text)
    }

    pub fn create_key_value_with_value(key: &str, value: &str) -> Option<TomlKeyValue> {
        Self::create_from_text(&format!("{key} = {value}"))
    }

    pub fn create_table(name: &str) -> Option<TomlTable> {
        Self::create_from_text(&format!("[{name}]"))
    }

    pub fn create_table_header(name: &str) -> Option<TomlTableHeader> {
        Self::create_from_text(&format!("[{name}]"))
    }

    pub fn create_array(contents: &str) -> Option<TomlArray> {
        Self::create_from_text(&format!("dummy = [{contents}]"))
    }

    pub fn create_inline_table(contents: &str) -> Option<TomlInlineTable> {
        Self::create_from_text(&format!("dummy = {{{contents}}}"))
    }
}
