//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/TomlKeyValueCompletionProviderBase.kt

use rover_db::RoverDb;
use rover_ide::framework::completion::{CompletionParameters, CompletionResultSet};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::pattern::ProcessingContext;
use rover_syntax::toml_syntax::{TomlKeySegment, TomlKeyValue};

use crate::toml::util::get_closest_key_value_ancestor;

/// Completes either the key or the value of the key-value pair at the caret.
///
/// Implementors implement `CompletionProvider` by delegating to [`add_completions`].
///
/// [`add_completions`]: TomlKeyValueCompletionProviderBase::add_completions
pub trait TomlKeyValueCompletionProviderBase: Send + Sync {
    fn complete_key(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        key_value: &TomlKeyValue,
        result: &mut CompletionResultSet,
    );

    fn complete_value(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        key_value: &TomlKeyValue,
        result: &mut CompletionResultSet,
    );

    fn add_completions(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let Some(parent) = parameters.position.parent() else {
            return;
        };
        if let Some(segment) = TomlKeySegment::cast(parent) {
            let key_value = segment
                .syntax()
                .parent()
                .and_then(|key| key.parent())
                .and_then(TomlKeyValue::cast);
            let Some(key_value) = key_value else {
                tracing::error!("the pattern must not allow keys outside of key-values");
                return;
            };
            self.complete_key(db, parameters, &key_value, result);
        } else {
            let Some(key_value) = get_closest_key_value_ancestor(&parameters.position_element())
            else {
                return;
            };
            self.complete_value(db, parameters, &key_value, result);
        }
    }
}
