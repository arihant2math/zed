//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/resolve/CargoTomlDependencyFeaturesReferenceProvider.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxNode;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::toml_syntax::{
    TomlArray, TomlKeySegment, TomlLiteral, TomlLiteralKind, TomlValue,
};

use crate::resolve::cargo_toml_feature_dependency_reference_provider::{
    handle_content_change, literal_value_range,
};
use crate::resolve::cargo_toml_name_resolution::CargoTomlNameResolutionExt;
use crate::toml::util::{UtilTomlValueExt, find_dependency_toml_file};

/// Consider `Cargo.toml`:
/// ```text
/// [dependencies]
/// foo = { version = "*", features = ["bar"] }
///                                    #^ Provides a reference for "bar"
///
/// [dependencies.foo]
/// features = ["baz"]
///             #^ Provides a reference for "baz"
/// ```
///
/// See `CargoTomlDependencyFeaturesCompletionProvider`.
#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlDependencyFeaturesReferenceProvider;

impl CargoTomlDependencyFeaturesReferenceProvider {
    pub fn get_references_by_element(
        &self,
        element: &SyntaxNode,
    ) -> Vec<CargoTomlDependencyFeatureReference> {
        match TomlLiteral::cast(element.clone()) {
            Some(literal) => vec![CargoTomlDependencyFeatureReference::new(literal)],
            None => Vec::new(),
        }
    }
}

/// A reference from a feature name in the `features` array of a dependency to the feature
/// declared in the `Cargo.toml` of that dependency.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CargoTomlDependencyFeatureReference {
    element: TomlLiteral,
}

impl CargoTomlDependencyFeatureReference {
    pub fn new(element: TomlLiteral) -> CargoTomlDependencyFeatureReference {
        CargoTomlDependencyFeatureReference { element }
    }

    pub fn element(&self) -> &TomlLiteral {
        &self.element
    }

    pub fn range_in_element(&self) -> TextRange {
        literal_value_range(&self.element)
    }

    pub fn multi_resolve(&self, db: &RoverDb) -> Vec<TomlKeySegment> {
        let Some(TomlLiteralKind::String(string)) = self.element.kind() else {
            return Vec::new();
        };
        let Some(literal_value) = string.value() else {
            return Vec::new();
        };
        let Some(parent_array) = self.element.syntax().parent().and_then(TomlArray::cast) else {
            return Vec::new();
        };
        let Some(pkg_name) = TomlValue::Array(parent_array)
            .containing_dependency_key()
            .map(|key| key.syntax().text())
        else {
            return Vec::new();
        };
        match find_dependency_toml_file(db, &self.element, &pkg_name) {
            Some(dep_toml) => dep_toml.resolve_feature(&literal_value, false),
            None => Vec::new(),
        }
    }

    pub fn handle_element_rename(&self, _db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        handle_content_change(editor, &self.element, self.range_in_element(), new_name);
    }
}
