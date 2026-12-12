//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/CargoTomlDependencyFeaturesCompletionProvider.kt

use rover_db::RoverDb;
use rover_ide::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::pattern::ProcessingContext;
use rover_syntax::red::SyntaxNode;
use rover_syntax::toml_syntax::{TomlArray, TomlValue};
use rustc_hash::FxHashSet;

use crate::completion::cargo_toml_lookup_elements::lookup_element_for_feature;
use crate::resolve::cargo_toml_name_resolution::CargoTomlNameResolutionExt;
use crate::toml::util::{UtilTomlValueExt, find_dependency_toml_file};

/// Completes the features of a dependency in `Cargo.toml`:
/// ```toml
/// [dependencies]
/// foo = { version = "*", features = ["<caret>"] }
///
/// [dependencies.foo]
/// features = ["<caret>"]
/// ```
///
/// See `CargoTomlDependencyFeaturesReferenceProvider`.
#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlDependencyFeaturesCompletionProvider;

impl CompletionProvider for CargoTomlDependencyFeaturesCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let Some(containing_array) = parameters
            .position
            .parent_ancestors()
            .find_map(TomlArray::cast)
        else {
            return;
        };
        let Some(pkg_name) = TomlValue::Array(containing_array.clone())
            .containing_dependency_key()
            .map(|key| key.syntax().text())
        else {
            return;
        };

        let Some(dep_toml) = find_dependency_toml_file(db, &containing_array, &pkg_name) else {
            return;
        };
        let Some(original_array) = original_array(&parameters.original_file, &containing_array)
        else {
            return;
        };
        let present_features: FxHashSet<String> = original_array
            .elements()
            .filter_map(|element| element.string_value())
            .collect();
        result.add_all_elements(
            dep_toml
                .all_features(false)
                .filter(|feature| {
                    feature
                        .name()
                        .is_none_or(|name| !present_features.contains(&name))
                })
                .map(|feature| lookup_element_for_feature(&feature)),
        );
    }
}

/// The array of `original_file` that `array`, an array of the file copy completion runs on,
/// is a copy of.
fn original_array(original_file: &SyntaxNode, array: &TomlArray) -> Option<TomlArray> {
    let start = array.syntax().text_range().start();
    original_file
        .token_at_offset(start)
        .right_biased()?
        .parent_ancestors()
        .filter(|node| node.text_range().start() == start)
        .find_map(TomlArray::cast)
}
