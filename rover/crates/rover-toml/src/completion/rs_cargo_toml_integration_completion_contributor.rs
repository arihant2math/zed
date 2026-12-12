//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/RsCargoTomlIntegrationCompletionContributor.kt

use std::sync::Arc;

use rover_db::RoverDb;
use rover_ide::completion::rs_completion_provider::RsCompletionProvider;
use rover_ide::framework::completion::{
    CompletionContributor, CompletionParameters, CompletionProviders, CompletionResultSet,
    CompletionType,
};

use crate::completion::cargo_toml_completion_contributor::extend_with_db_pattern;
use crate::completion::rs_cfg_feature_completion_provider::RsCfgFeatureCompletionProvider;
use crate::toml::util::toml_plugin_is_abi_compatible;

/// Provides completion in **Rust** files for elements that point to TOML elements, e.g. for
/// cargo features.
pub struct RsCargoTomlIntegrationCompletionContributor {
    providers: CompletionProviders,
}

impl RsCargoTomlIntegrationCompletionContributor {
    pub fn new() -> RsCargoTomlIntegrationCompletionContributor {
        let mut contributor = RsCargoTomlIntegrationCompletionContributor {
            providers: CompletionProviders::new(),
        };
        if toml_plugin_is_abi_compatible() {
            contributor.extend(
                Some(CompletionType::Basic),
                Arc::new(RsCfgFeatureCompletionProvider),
            );
        }
        contributor
    }

    fn extend(
        &mut self,
        completion_type: Option<CompletionType>,
        provider: Arc<dyn RsCompletionProvider>,
    ) {
        let pattern = provider.element_pattern();
        extend_with_db_pattern(&mut self.providers, completion_type, pattern, provider);
    }
}

impl Default for RsCargoTomlIntegrationCompletionContributor {
    fn default() -> RsCargoTomlIntegrationCompletionContributor {
        RsCargoTomlIntegrationCompletionContributor::new()
    }
}

impl CompletionContributor for RsCargoTomlIntegrationCompletionContributor {
    fn fill_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        result: &mut CompletionResultSet,
    ) {
        self.providers
            .fill_completion_variants(db, parameters, result);
    }
}
