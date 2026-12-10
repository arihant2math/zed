//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/CargoTomlCompletionContributor.kt

use std::sync::Arc;

use rover_core::lang_core::DbPsiPattern;
use rover_db::RoverDb;
use rover_ide::framework::completion::{
    CompletionContributor, CompletionParameters, CompletionProvider, CompletionProviders,
    CompletionResultSet, CompletionType, LookupElement,
};
use rover_syntax::pattern::ProcessingContext;

use crate::completion::cargo_toml_dependency_completion_providers::{
    CargoTomlDependencyCompletionProvider, CargoTomlSpecificDependencyHeaderCompletionProvider,
    CargoTomlSpecificDependencyVersionCompletionProvider,
};
use crate::completion::cargo_toml_dependency_features_completion_provider::CargoTomlDependencyFeaturesCompletionProvider;
use crate::completion::cargo_toml_feature_dependency_completion_provider::CargoTomlFeatureDependencyCompletionProvider;
use crate::completion::cargo_toml_known_values_completion_provider::CargoTomlKnownValuesCompletionProvider;
use crate::completion::cargo_toml_schema_values_completion_provider::CargoTomlSchemaValuesCompletionProvider;
use crate::completion::cargo_toml_workspace_completion_provider::CargoTomlWorkspaceCompletionProvider;
use crate::completion::local_cargo_toml_dependency_completion_providers::{
    CargoTomlDependencyKeysCompletionProvider, LocalCargoTomlInlineTableVersionCompletionProvider,
};
use crate::completion::rs_toml_keys_completion_provider::CargoTomlKeysCompletionProvider;
use crate::resolve::cargo_toml_reference_contributor::{
    CargoTomlReference, CargoTomlReferenceContributor,
};
use crate::toml::cargo_toml_psi_pattern::CargoTomlPsiPattern;
use crate::toml::util::toml_plugin_is_abi_compatible;

/// The contributor of completions in `Cargo.toml` files.
pub struct CargoTomlCompletionContributor {
    providers: CompletionProviders,
}

impl CargoTomlCompletionContributor {
    pub fn new() -> CargoTomlCompletionContributor {
        let mut providers = CompletionProviders::new();
        if toml_plugin_is_abi_compatible() {
            let basic = Some(CompletionType::Basic);
            let known_values =
                |values: &[&str]| values.iter().map(|it| it.to_string()).collect::<Vec<_>>();
            extend_with_db_pattern(
                &mut providers,
                basic,
                CargoTomlPsiPattern::in_key(),
                Arc::new(CargoTomlKeysCompletionProvider::new()),
            );
            extend_with_db_pattern(
                &mut providers,
                basic,
                CargoTomlPsiPattern::in_key(),
                Arc::new(CargoTomlWorkspaceCompletionProvider),
            );
            extend_with_db_pattern(
                &mut providers,
                basic,
                CargoTomlPsiPattern::in_value(),
                Arc::new(CargoTomlSchemaValuesCompletionProvider),
            );
            extend_with_db_pattern(
                &mut providers,
                basic,
                CargoTomlPsiPattern::in_value_with_key("license"),
                Arc::new(CargoTomlKnownValuesCompletionProvider::new(known_values(
                    POPULAR_SPDX_LICENSES,
                ))),
            );
            extend_with_db_pattern(
                &mut providers,
                basic,
                CargoTomlPsiPattern::in_feature_dependency_array(),
                Arc::new(CargoTomlFeatureDependencyCompletionProvider),
            );
            extend_with_db_pattern(
                &mut providers,
                basic,
                CargoTomlPsiPattern::in_dependency_package_feature_array(),
                Arc::new(CargoTomlDependencyFeaturesCompletionProvider),
            );
            extend_with_db_pattern(
                &mut providers,
                basic,
                CargoTomlPsiPattern::in_dependency_table_key(),
                Arc::new(CargoTomlDependencyKeysCompletionProvider::new()),
            );

            // Available using both Crates.io API & Crates Local Index
            extend_with_db_pattern(
                &mut providers,
                basic,
                CargoTomlPsiPattern::in_dependency_key_value(),
                Arc::new(CargoTomlDependencyCompletionProvider::new()),
            );
            extend_with_db_pattern(
                &mut providers,
                basic,
                CargoTomlPsiPattern::in_specific_dependency_header_key(),
                Arc::new(CargoTomlSpecificDependencyHeaderCompletionProvider::new()),
            );
            extend_with_db_pattern(
                &mut providers,
                basic,
                CargoTomlPsiPattern::in_specific_dependency_key_value(),
                Arc::new(CargoTomlSpecificDependencyVersionCompletionProvider::new()),
            );

            // Available only using Crates Local Index
            extend_with_db_pattern(
                &mut providers,
                basic,
                CargoTomlPsiPattern::in_dependency_inline_table_version(),
                Arc::new(LocalCargoTomlInlineTableVersionCompletionProvider),
            );
        }
        CargoTomlCompletionContributor { providers }
    }
}

impl Default for CargoTomlCompletionContributor {
    fn default() -> CargoTomlCompletionContributor {
        CargoTomlCompletionContributor::new()
    }
}

impl CompletionContributor for CargoTomlCompletionContributor {
    fn fill_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        result: &mut CompletionResultSet,
    ) {
        self.providers
            .fill_completion_variants(db, parameters, result);
        if parameters.completion_type == CompletionType::Basic {
            add_reference_variants(db, parameters, result);
        }
    }
}

/// Adds the variants of the references containing the caret, each matched against the text of
/// its reference before the caret, like IntelliJ's `LegacyCompletionContributor` does.
fn add_reference_variants(
    db: &RoverDb,
    parameters: &CompletionParameters,
    result: &mut CompletionResultSet,
) {
    let Some(element) = parameters.position.parent() else {
        return;
    };
    let Some(offset_in_element) = parameters.offset.checked_sub(element.text_range().start())
    else {
        return;
    };
    let element_text = element.text();
    for reference in CargoTomlReferenceContributor::get_references(db, &element) {
        let CargoTomlReference::File(reference) = reference else {
            continue;
        };
        let range = reference.range_in_element;
        if !range.contains_inclusive(offset_in_element) {
            continue;
        }
        let Some(prefix) =
            element_text.get(usize::from(range.start())..usize::from(offset_in_element))
        else {
            continue;
        };
        let mut result = result.with_prefix_matcher(prefix);
        result.add_all_elements(
            reference
                .variants(db)
                .into_iter()
                .map(|item| LookupElement::create(item.name())),
        );
    }
}

const POPULAR_SPDX_LICENSES: &[&str] = &[
    "AGPL-3",
    "Apache-2.0",
    "BSD-2",
    "BSD-3",
    "BSL-1",
    "CC0-1",
    "EPL-2",
    "GPL-2",
    "GPL-3",
    "LGPL-2",
    "MIT",
    "MPL-2",
];

/// Registers `provider` for the positions matching `pattern`, including its conditions that
/// query the database.
pub(crate) fn extend_with_db_pattern(
    providers: &mut CompletionProviders,
    completion_type: Option<CompletionType>,
    pattern: impl Into<DbPsiPattern>,
    provider: Arc<dyn CompletionProvider>,
) {
    let pattern = pattern.into();
    let syntactic = pattern.pattern().clone();
    providers.extend(
        completion_type,
        syntactic,
        Arc::new(DbPatternCompletionProvider { pattern, provider }),
    );
}

/// Runs `provider` only if the database conditions of `pattern` accept the position.
struct DbPatternCompletionProvider {
    pattern: DbPsiPattern,
    provider: Arc<dyn CompletionProvider>,
}

impl CompletionProvider for DbPatternCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        if self
            .pattern
            .accepts_in(db, &parameters.position_element(), context)
        {
            self.provider
                .add_completion_variants(db, parameters, context, result);
        }
    }
}
