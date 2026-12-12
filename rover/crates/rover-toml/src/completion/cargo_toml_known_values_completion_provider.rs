//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/CargoTomlKnownValuesCompletionProvider.kt

use rover_db::RoverDb;
use rover_ide::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, LookupElement,
};
use rover_syntax::pattern::ProcessingContext;

use crate::toml::util::{StringValueInsertionHandler, get_closest_key_value_ancestor};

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
        _db: &RoverDb,
        parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let Some(key_value) = get_closest_key_value_ancestor(&parameters.position_element()) else {
            return;
        };
        result.add_all_elements(self.known_values.iter().map(|value| {
            LookupElement::create(value.as_str())
                .with_insert_handler(StringValueInsertionHandler::new(key_value.clone()))
        }));
    }
}
