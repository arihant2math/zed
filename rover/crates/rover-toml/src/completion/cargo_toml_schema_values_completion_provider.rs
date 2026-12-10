//! Completes the values of `Cargo.toml` keys restricted to a set of strings by the bundled
//! schema of Cargo manifests, e.g. `edition`, `resolver` or lint levels.

use rover_db::RoverDb;
use rover_ide::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, LookupElement,
};
use rover_syntax::pattern::ProcessingContext;
use serde_json::Value;

use crate::json_schema::cargo_toml_schema::{CargoTomlSchema, key_value_path};
use crate::toml::util::{StringValueInsertionHandler, get_closest_key_value_ancestor};

#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlSchemaValuesCompletionProvider;

impl CompletionProvider for CargoTomlSchemaValuesCompletionProvider {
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
        let Some(path) = key_value_path(&key_value) else {
            return;
        };
        let mut values: Vec<&str> = Vec::new();
        for node in CargoTomlSchema::get().nodes_at(&path) {
            for value in node.enum_values() {
                if let Value::String(value) = value
                    && !values.contains(&value.as_str())
                {
                    values.push(value);
                }
            }
        }
        result.add_all_elements(values.into_iter().map(|value| {
            LookupElement::create(value)
                .with_insert_handler(StringValueInsertionHandler::new(key_value.clone()))
        }));
    }
}
