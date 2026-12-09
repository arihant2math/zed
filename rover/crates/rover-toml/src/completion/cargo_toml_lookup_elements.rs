//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/CargoTomlLookupElements.kt

use rover_ide::framework::completion::LookupElement;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::toml_syntax::TomlKeySegment;

use crate::toml::util::StringLiteralInsertionHandler;

pub fn lookup_element_for_feature(feature: &TomlKeySegment) -> LookupElement {
    LookupElement::create(feature.syntax().text())
        .with_psi_element(feature.syntax().node_key())
        .with_insert_handler(StringLiteralInsertionHandler)
}
