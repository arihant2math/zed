//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/CargoTomlFeatureDependencyCompletionProvider.kt

use rover_db::RoverDb;
use rover_ide::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};
use rover_syntax::pattern::ProcessingContext;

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
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        todo!()
    }
}
