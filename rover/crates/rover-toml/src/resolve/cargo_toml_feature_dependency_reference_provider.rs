//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/resolve/CargoTomlFeatureDependencyReferenceProvider.kt

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxNode;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::toml_syntax::{
    TomlElement, TomlKeySegment, TomlLiteral, TomlLiteralKind, TomlPsiFactory,
};

use crate::resolve::cargo_toml_name_resolution::CargoTomlNameResolutionExt;
use crate::toml::util::find_dependency_toml_file;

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
        let Some(TomlLiteralKind::String(string)) = self.element.kind() else {
            return Vec::new();
        };
        let Some(literal_value) = string.value() else {
            return Vec::new();
        };
        if let Some((first_segment, feature_name)) = literal_value.split_once('/') {
            let dep_name = first_segment.strip_suffix('?').unwrap_or(first_segment);
            match find_dependency_toml_file(db, &self.element, dep_name) {
                Some(dep_toml) => dep_toml.resolve_feature(feature_name, false),
                None => Vec::new(),
            }
        } else {
            let dep_only = literal_value.starts_with("dep:");
            match self.element.containing_file() {
                Some(toml_file) => toml_file.resolve_feature(
                    literal_value.strip_prefix("dep:").unwrap_or(&literal_value),
                    dep_only,
                ),
                None => Vec::new(),
            }
        }
    }

    pub fn handle_element_rename(&self, _db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        let value_range = self.range_in_element();
        let text = self.element.syntax().text();
        let range = match text[value_range].find('/') {
            Some(separator_index) => TextRange::new(
                value_range.start() + TextSize::of(&text[value_range][..=separator_index]),
                value_range.end(),
            ),
            None => value_range,
        };
        handle_content_change(editor, &self.element, range, new_name);
    }
}

/// Replaces `range` (relative to the literal) of the text of `literal` with `new_content`.
pub(crate) fn handle_content_change(
    editor: &mut SyntaxEditor,
    literal: &TomlLiteral,
    range: TextRange,
    new_content: &str,
) {
    let old_text = literal.syntax().text();
    let new_text = format!(
        "{}{new_content}{}",
        &old_text[..range.start().into()],
        &old_text[range.end().into()..]
    );
    if let Some(new_literal) = TomlPsiFactory::create_literal(&new_text) {
        editor.replace(literal.syntax().clone(), new_literal.syntax().clone());
    }
}

/// The range of the contents of a string literal relative to the literal, or of the whole
/// literal if it isn't a string.
pub(crate) fn literal_value_range(literal: &TomlLiteral) -> TextRange {
    match literal.kind() {
        Some(TomlLiteralKind::String(string)) => {
            let start = literal.token().map_or(TextSize::ZERO, |token| {
                token.text_range().start() - literal.syntax().text_range().start()
            });
            string.value_range().shift_right(start)
        }
        _ => TextRange::up_to(literal.syntax().text_range().len()),
    }
}
