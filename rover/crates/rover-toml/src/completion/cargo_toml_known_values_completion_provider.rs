//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/CargoTomlKnownValuesCompletionProvider.kt

use rover_db::RoverDb;
use rover_ide::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};
use rover_syntax::pattern::ProcessingContext;

/// Completes the value of a key from a fixed list of values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CargoTomlKnownValuesCompletionProvider {
    known_values: Vec<String>,
}

impl CargoTomlKnownValuesCompletionProvider {
    pub fn new(known_values: Vec<String>) -> CargoTomlKnownValuesCompletionProvider {
        CargoTomlKnownValuesCompletionProvider { known_values }
    }
}

impl CompletionProvider for CargoTomlKnownValuesCompletionProvider {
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
