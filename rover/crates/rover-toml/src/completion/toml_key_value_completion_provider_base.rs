//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/TomlKeyValueCompletionProviderBase.kt

use rover_db::RoverDb;
use rover_ide::framework::completion::{CompletionParameters, CompletionResultSet};
use rover_syntax::pattern::ProcessingContext;
use rover_syntax::toml_syntax::TomlKeyValue;

/// Completes either the key or the value of the key-value pair at the caret.
///
/// Implementors implement `CompletionProvider` by delegating to [`add_completions`].
///
/// [`add_completions`]: TomlKeyValueCompletionProviderBase::add_completions
pub trait TomlKeyValueCompletionProviderBase: Send + Sync {
    fn complete_key(&self, db: &RoverDb, key_value: &TomlKeyValue, result: &mut CompletionResultSet);

    fn complete_value(&self, db: &RoverDb, key_value: &TomlKeyValue, result: &mut CompletionResultSet);

    fn add_completions(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        todo!()
    }
}
