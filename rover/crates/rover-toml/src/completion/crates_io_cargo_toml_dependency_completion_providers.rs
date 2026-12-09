//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/CratesIoCargoTomlDependencyCompletionProviders.kt

use rover_db::RoverDb;
use rover_ide::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};
use rover_syntax::pattern::ProcessingContext;
use rover_syntax::toml_syntax::TomlKeyValue;

use crate::completion::toml_key_value_completion_provider_base::TomlKeyValueCompletionProviderBase;

/// Completes dependencies with their latest crates.io versions, see
/// `CargoTomlPsiPattern::in_dependency_key_value`.
#[derive(Debug, Clone, Copy, Default)]
pub struct CratesIoCargoTomlDependencyCompletionProvider;

impl TomlKeyValueCompletionProviderBase for CratesIoCargoTomlDependencyCompletionProvider {
    fn complete_key(&self, db: &RoverDb, key_value: &TomlKeyValue, result: &mut CompletionResultSet) {
        todo!()
    }

    fn complete_value(&self, db: &RoverDb, key_value: &TomlKeyValue, result: &mut CompletionResultSet) {
        todo!()
    }
}

impl CompletionProvider for CratesIoCargoTomlDependencyCompletionProvider {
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

/// Completes crate names in specific dependency table headers, see
/// `CargoTomlPsiPattern::in_specific_dependency_header_key`.
#[derive(Debug, Clone, Copy, Default)]
pub struct CratesIoCargoTomlSpecificDependencyHeaderCompletionProvider;

impl CompletionProvider for CratesIoCargoTomlSpecificDependencyHeaderCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        todo!()
    }
}

/// Completes the version of a specific dependency, see
/// `CargoTomlPsiPattern::in_specific_dependency_key_value`.
#[derive(Debug, Clone, Copy, Default)]
pub struct CratesIoCargoTomlSpecificDependencyVersionCompletionProvider;

impl TomlKeyValueCompletionProviderBase for CratesIoCargoTomlSpecificDependencyVersionCompletionProvider {
    fn complete_key(&self, db: &RoverDb, key_value: &TomlKeyValue, result: &mut CompletionResultSet) {
        todo!()
    }

    fn complete_value(&self, db: &RoverDb, key_value: &TomlKeyValue, result: &mut CompletionResultSet) {
        todo!()
    }
}

impl CompletionProvider for CratesIoCargoTomlSpecificDependencyVersionCompletionProvider {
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
