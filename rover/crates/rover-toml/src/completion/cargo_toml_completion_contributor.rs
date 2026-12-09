//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/CargoTomlCompletionContributor.kt

use std::sync::Arc;

use rover_core::lang_core::DbPsiPattern;
use rover_db::RoverDb;
use rover_ide::framework::completion::{
    CompletionContributor, CompletionParameters, CompletionProvider, CompletionProviders, CompletionResultSet,
    CompletionType,
};
use rover_syntax::pattern::ProcessingContext;

use crate::completion::cargo_toml_dependency_completion_providers::{
    CargoTomlDependencyCompletionProvider, CargoTomlSpecificDependencyHeaderCompletionProvider,
    CargoTomlSpecificDependencyVersionCompletionProvider,
};
use crate::completion::cargo_toml_dependency_features_completion_provider::CargoTomlDependencyFeaturesCompletionProvider;
use crate::completion::cargo_toml_feature_dependency_completion_provider::CargoTomlFeatureDependencyCompletionProvider;
use crate::completion::cargo_toml_known_values_completion_provider::CargoTomlKnownValuesCompletionProvider;
use crate::completion::local_cargo_toml_dependency_completion_providers::{
    CargoTomlDependencyKeysCompletionProvider, LocalCargoTomlInlineTableVersionCompletionProvider,
};
use crate::completion::rs_toml_keys_completion_provider::CargoTomlKeysCompletionProvider;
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
            let known_values = |values: &[&str]| values.iter().map(|it| it.to_string()).collect::<Vec<_>>();
            extend_with_db_pattern(
                &mut providers,
                basic,
                CargoTomlPsiPattern::in_key(),
                Arc::new(CargoTomlKeysCompletionProvider::new()),
            );
            extend_with_db_pattern(
                &mut providers,
                basic,
                CargoTomlPsiPattern::in_value_with_key("edition"),
                Arc::new(CargoTomlKnownValuesCompletionProvider::new(known_values(&["2015", "2018", "2021"]))),
            );
            extend_with_db_pattern(
                &mut providers,
                basic,
                CargoTomlPsiPattern::in_value_with_key("license"),
                Arc::new(CargoTomlKnownValuesCompletionProvider::new(known_values(POPULAR_SPDX_LICENSES))),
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
        self.providers.fill_completion_variants(db, parameters, result);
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
        if self.pattern.accepts_in(db, &parameters.position_element(), context) {
            self.provider.add_completion_variants(db, parameters, context, result);
        }
    }
}
