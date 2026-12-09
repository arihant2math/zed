//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/resolve/CargoTomlDependencyFeaturesReferenceProvider.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxNode;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::toml_syntax::{TomlKeySegment, TomlLiteral};

use crate::resolve::cargo_toml_feature_dependency_reference_provider::literal_value_range;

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
        todo!()
    }

    pub fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        todo!()
    }
}
