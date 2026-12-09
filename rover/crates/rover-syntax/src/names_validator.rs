//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/RsNamesValidator.kt

use crate::generated::SyntaxKind::{IDENTIFIER, QUOTE_IDENTIFIER};
use crate::lexer::get_rust_lexer_token_type;
use crate::token_type::RS_KEYWORDS;

pub struct RsNamesValidator;

impl RsNamesValidator {
    pub const RESERVED_LIFETIME_NAMES: &'static [&'static str] = &["'static", "'_"];

    pub const RESERVED_KEYWORDS: &'static [&'static str] = &[
        "abstract", "become", "do", "final", "override", "priv", "typeof", "unsized", "virtual",
    ];

    pub fn is_identifier(name: &str) -> bool {
        match get_rust_lexer_token_type(name) {
            Some(IDENTIFIER) => !Self::RESERVED_KEYWORDS.contains(&name),
            Some(QUOTE_IDENTIFIER) => true,
            _ => false,
        }
    }

    pub fn is_keyword(name: &str) -> bool {
        get_rust_lexer_token_type(name).is_some_and(|kind| RS_KEYWORDS.contains(kind.raw()))
    }
}

pub fn is_valid_rust_variable_identifier(name: &str) -> bool {
    get_rust_lexer_token_type(name) == Some(IDENTIFIER)
        && !RsNamesValidator::RESERVED_KEYWORDS.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_names_validator() {
        assert!(RsNamesValidator::is_identifier("foo"));
        assert!(RsNamesValidator::is_identifier("r#fn"));
        assert!(RsNamesValidator::is_identifier("'a"));
        assert!(RsNamesValidator::is_identifier("union"));
        assert!(!RsNamesValidator::is_identifier("fn"));
        assert!(!RsNamesValidator::is_identifier("typeof"));
        assert!(!RsNamesValidator::is_identifier("foo bar"));
        assert!(!RsNamesValidator::is_identifier("1foo"));
        assert!(!RsNamesValidator::is_identifier(""));

        assert!(RsNamesValidator::is_keyword("fn"));
        assert!(RsNamesValidator::is_keyword("Self"));
        assert!(!RsNamesValidator::is_keyword("true"));
        assert!(!RsNamesValidator::is_keyword("dyn"));
        assert!(!RsNamesValidator::is_keyword("foo"));

        assert!(is_valid_rust_variable_identifier("foo"));
        assert!(!is_valid_rust_variable_identifier("'a"));
        assert!(!is_valid_rust_variable_identifier("virtual"));
        assert!(!is_valid_rust_variable_identifier("match"));
    }
}
