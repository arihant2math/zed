//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/resolve/CargoTomlFeatureDependencyReferenceProvider.kt

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxNode;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::toml_syntax::{TomlKeySegment, TomlLiteral, TomlLiteralKind};

/// Consider `Cargo.toml`:
/// ```text
/// [features]
/// foo = []
/// bar = [ "foo" ]
///         #^ Provides a reference for "foo"
/// baz = [ "some_dependency_package/feature_name" ]
///         #^ and for "some_dependency_package/feature_name"
/// ```
///
/// See `CargoTomlFeatureDependencyCompletionProvider`.
#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlFeatureDependencyReferenceProvider;

impl CargoTomlFeatureDependencyReferenceProvider {
    pub fn get_references_by_element(
        &self,
        element: &SyntaxNode,
    ) -> Vec<CargoTomlFeatureDependencyReference> {
        match TomlLiteral::cast(element.clone()) {
            Some(literal) => vec![CargoTomlFeatureDependencyReference::new(literal)],
            None => Vec::new(),
        }
    }
}

/// A reference from an entry of a feature list to a feature of the same package, or, for
/// `package/feature` entries, to a feature of a dependency.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CargoTomlFeatureDependencyReference {
    element: TomlLiteral,
}

impl CargoTomlFeatureDependencyReference {
    pub fn new(element: TomlLiteral) -> CargoTomlFeatureDependencyReference {
        CargoTomlFeatureDependencyReference { element }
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

/// The range of the contents of a string literal relative to the literal, or of the whole
/// literal if it isn't a string.
pub(crate) fn literal_value_range(literal: &TomlLiteral) -> TextRange {
    match literal.kind() {
        Some(TomlLiteralKind::String(string)) => {
            let start = literal
                .token()
                .map_or(TextSize::ZERO, |token| {
                    token.text_range().start() - literal.syntax().text_range().start()
                });
            string.value_range().shift_right(start)
        }
        _ => TextRange::up_to(literal.syntax().text_range().len()),
    }
}
