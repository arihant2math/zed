//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/CargoTomlLookupElements.kt

use rover_ide::framework::completion::LookupElement;
use rover_syntax::toml_syntax::TomlKeySegment;

pub fn lookup_element_for_feature(feature: &TomlKeySegment) -> LookupElement {
    todo!()
}
