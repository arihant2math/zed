//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/CargoTomlDependencyCompletionProviders.kt

use rover_base::experiments::RsExperiments;
use rover_base::openapiext::is_feature_enabled;
use rover_db::RoverDb;
use rover_ide::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet,
};
use rover_syntax::pattern::ProcessingContext;

use crate::completion::crates_io_cargo_toml_dependency_completion_providers::{
    CratesIoCargoTomlDependencyCompletionProvider,
    CratesIoCargoTomlSpecificDependencyHeaderCompletionProvider,
    CratesIoCargoTomlSpecificDependencyVersionCompletionProvider,
};
use crate::completion::local_cargo_toml_dependency_completion_providers::{
    LocalCargoTomlDependencyCompletionProvider,
    LocalCargoTomlSpecificDependencyHeaderCompletionProvider,
    LocalCargoTomlSpecificDependencyVersionCompletionProvider,
};

/// Delegates to the local crates index provider if the index is enabled, otherwise to the
/// crates.io API provider.
pub(crate) trait CargoTomlCompletionProviderDelegate: Send + Sync {
    fn local_completion_provider(&self) -> &dyn CompletionProvider;

    fn crates_io_completion_provider(&self) -> &dyn CompletionProvider;

    fn delegate(&self) -> &dyn CompletionProvider {
        if is_feature_enabled(RsExperiments::CRATES_LOCAL_INDEX) {
            self.local_completion_provider()
        } else {
            self.crates_io_completion_provider()
        }
    }

    fn add_completions(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        self.delegate()
            .add_completion_variants(db, parameters, context, result);
    }
}

macro_rules! delegating_provider {
    ($name:ident, $local:ident, $crates_io:ident) => {
        #[derive(Debug, Default)]
        pub struct $name {
            local_completion_provider: $local,
            crates_io_completion_provider: $crates_io,
        }

        impl $name {
            pub fn new() -> $name {
                $name::default()
            }
        }

        impl CargoTomlCompletionProviderDelegate for $name {
            fn local_completion_provider(&self) -> &dyn CompletionProvider {
                &self.local_completion_provider
            }

            fn crates_io_completion_provider(&self) -> &dyn CompletionProvider {
                &self.crates_io_completion_provider
            }
        }

        impl CompletionProvider for $name {
            fn add_completion_variants(
                &self,
                db: &RoverDb,
                parameters: &CompletionParameters,
                context: &ProcessingContext,
                result: &mut CompletionResultSet,
            ) {
                self.add_completions(db, parameters, context, result);
            }
        }
    };
}

delegating_provider!(
    CargoTomlDependencyCompletionProvider,
    LocalCargoTomlDependencyCompletionProvider,
    CratesIoCargoTomlDependencyCompletionProvider
);

delegating_provider!(
    CargoTomlSpecificDependencyHeaderCompletionProvider,
    LocalCargoTomlSpecificDependencyHeaderCompletionProvider,
    CratesIoCargoTomlSpecificDependencyHeaderCompletionProvider
);

delegating_provider!(
    CargoTomlSpecificDependencyVersionCompletionProvider,
    LocalCargoTomlSpecificDependencyVersionCompletionProvider,
    CratesIoCargoTomlSpecificDependencyVersionCompletionProvider
);
