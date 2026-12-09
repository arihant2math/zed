//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/CargoTomlDependencyFeaturesCompletionProvider.kt

use rover_db::RoverDb;
use rover_ide::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};
use rover_syntax::pattern::ProcessingContext;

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
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        todo!()
    }
}
