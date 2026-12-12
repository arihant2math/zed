//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/CargoTomlFeatureDependencyCompletionProvider.kt

use rover_cargo::project::workspace::PackageOrigin;
use rover_db::RoverDb;
use rover_ide::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, LookupElement,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::pattern::ProcessingContext;
use rover_syntax::toml_syntax::{TomlFile, TomlKeyValue};

use crate::completion::cargo_toml_lookup_elements::lookup_element_for_feature;
use crate::resolve::cargo_toml_name_resolution::CargoTomlNameResolutionExt;
use crate::toml::util::{StringLiteralInsertionHandler, UtilPackageExt, UtilTomlElementExt};

/// Completes the features of the package and of its dependencies (as `dep/feature`) in the
/// dependencies of a feature in `Cargo.toml`:
/// ```toml
/// [features]
/// foo = []
/// bar = [ "f<caret>" ]
/// ```
///
/// See `CargoTomlFeatureDependencyReferenceProvider`.
#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlFeatureDependencyCompletionProvider;

impl CompletionProvider for CargoTomlFeatureDependencyCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let element = &parameters.position;
        let Some(toml_file) = element
            .parent()
            .and_then(|parent| TomlFile::cast(parent.root()))
        else {
            return;
        };

        let parent_feature = element
            .parent_ancestors()
            .find_map(TomlKeyValue::cast)
            .and_then(|key_value| key_value.key())
            .and_then(|key| {
                let mut segments = key.segments();
                let segment = segments.next()?;
                segments.next().is_none().then_some(segment)
            });
        let Some(parent_feature) = parent_feature else {
            return;
        };
        for feature in toml_file.all_features(false) {
            if feature == parent_feature {
                continue;
            }
            result.add_element(lookup_element_for_feature(&feature));
        }

        let Some(pkg) = toml_file.find_cargo_package_for_cargo_toml(db) else {
            return;
        };
        for dep in pkg.dependencies() {
            let dep_pkg = dep.pkg();
            if dep_pkg.origin() == PackageOrigin::Stdlib {
                continue;
            }
            let Some(dep_toml) = dep_pkg.get_package_cargo_toml_file(db) else {
                continue;
            };
            for feature in dep_toml.all_features(false) {
                result.add_element(
                    LookupElement::create(format!(
                        "{}/{}",
                        dep_pkg.name(),
                        feature.syntax().text()
                    ))
                    .with_psi_element(feature.syntax().node_key())
                    .with_insert_handler(StringLiteralInsertionHandler),
                );
            }
        }
    }
}
