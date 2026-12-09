//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/LocalCargoTomlDependencyCompletionProviders.kt

use std::sync::{Arc, LazyLock};

use rover_db::RoverDb;
use rover_ide::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, CompletionSorter, InsertHandler,
    InsertionContext, LookupElement, LookupElementWeigher,
};
use rover_ide::framework::prefix_matcher::CamelHumpMatcher;
use rover_syntax::pattern::ProcessingContext;
use rover_syntax::toml_syntax::{TomlKeySegment, TomlKeyValue};

use crate::completion::toml_key_value_completion_provider_base::TomlKeyValueCompletionProviderBase;
use crate::crates::local::CargoRegistryCrateVersion;

/// Completes dependencies and their versions from the local crates index.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalCargoTomlDependencyCompletionProvider;

impl TomlKeyValueCompletionProviderBase for LocalCargoTomlDependencyCompletionProvider {
    fn complete_key(&self, db: &RoverDb, key_value: &TomlKeyValue, result: &mut CompletionResultSet) {
        todo!()
    }

    fn complete_value(&self, db: &RoverDb, key_value: &TomlKeyValue, result: &mut CompletionResultSet) {
        todo!()
    }
}

impl CompletionProvider for LocalCargoTomlDependencyCompletionProvider {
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

/// Completes crate names in specific dependency table headers from the local crates index.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalCargoTomlSpecificDependencyHeaderCompletionProvider;

impl CompletionProvider for LocalCargoTomlSpecificDependencyHeaderCompletionProvider {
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

/// Completes the `version` key of a specific dependency and its versions from the local
/// crates index.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalCargoTomlSpecificDependencyVersionCompletionProvider;

impl TomlKeyValueCompletionProviderBase for LocalCargoTomlSpecificDependencyVersionCompletionProvider {
    fn complete_key(&self, db: &RoverDb, key_value: &TomlKeyValue, result: &mut CompletionResultSet) {
        todo!()
    }

    fn complete_value(&self, db: &RoverDb, key_value: &TomlKeyValue, result: &mut CompletionResultSet) {
        todo!()
    }
}

impl CompletionProvider for LocalCargoTomlSpecificDependencyVersionCompletionProvider {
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

/// Completes the keys of a dependency specification.
pub struct CargoTomlDependencyKeysCompletionProvider {
    dependency_keys: Vec<(&'static str, Arc<dyn InsertHandler>)>,
}

impl CargoTomlDependencyKeysCompletionProvider {
    pub fn new() -> CargoTomlDependencyKeysCompletionProvider {
        let default_key_insert_handler: Arc<dyn InsertHandler> = Arc::new(KeyInsertHandlerWithCompletion::default());
        let dependency_keys: Vec<(&'static str, Arc<dyn InsertHandler>)> = vec![
            ("branch", default_key_insert_handler.clone()),
            ("default-features", Arc::new(KeyInsertHandlerWithCompletion::new(" = ", 3))),
            ("features", Arc::new(KeyInsertHandlerWithCompletion::new(" = []", 4))),
            ("git", default_key_insert_handler.clone()),
            ("optional", Arc::new(KeyInsertHandlerWithCompletion::new(" = ", 3))),
            ("package", default_key_insert_handler.clone()),
            ("path", default_key_insert_handler.clone()),
            ("registry", default_key_insert_handler.clone()),
            ("rev", default_key_insert_handler.clone()),
            ("tag", default_key_insert_handler),
        ];
        CargoTomlDependencyKeysCompletionProvider { dependency_keys }
    }
}

impl Default for CargoTomlDependencyKeysCompletionProvider {
    fn default() -> CargoTomlDependencyKeysCompletionProvider {
        CargoTomlDependencyKeysCompletionProvider::new()
    }
}

impl CompletionProvider for CargoTomlDependencyKeysCompletionProvider {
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

/// Completes the version in an inline dependency table from the local crates index.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalCargoTomlInlineTableVersionCompletionProvider;

impl CompletionProvider for LocalCargoTomlInlineTableVersionCompletionProvider {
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

/// Inserts `inserted_value` after a key unless it is followed by `=`, moves the caret by
/// `caret_shift` and schedules completion of the value.
#[derive(Debug, Clone, PartialEq, Eq)]
struct KeyInsertHandlerWithCompletion {
    inserted_value: String,
    caret_shift: i64,
}

impl KeyInsertHandlerWithCompletion {
    fn new(inserted_value: impl Into<String>, caret_shift: i64) -> KeyInsertHandlerWithCompletion {
        KeyInsertHandlerWithCompletion {
            inserted_value: inserted_value.into(),
            caret_shift,
        }
    }
}

impl Default for KeyInsertHandlerWithCompletion {
    fn default() -> KeyInsertHandlerWithCompletion {
        KeyInsertHandlerWithCompletion::new(" = \"\"", 4)
    }
}

impl InsertHandler for KeyInsertHandlerWithCompletion {
    fn handle_insert(&self, context: &mut InsertionContext<'_>, item: &LookupElement) {
        todo!()
    }
}

fn make_version_completions(
    sorted_versions: &[CargoRegistryCrateVersion],
    key_value: &TomlKeyValue,
) -> Vec<LookupElement> {
    todo!()
}

/// Higher priorities first.
struct VersionPriorityWeigher;

impl LookupElementWeigher for VersionPriorityWeigher {
    fn id(&self) -> &str {
        "priority"
    }

    fn weigh(&self, element: &LookupElement, _matcher: &CamelHumpMatcher) -> f64 {
        -element.priority()
    }
}

/// Sorts versions by prefix matching degree, then by priority.
static VERSIONS_SORTER: LazyLock<CompletionSorter> = LazyLock::new(|| {
    CompletionSorter::default_sorter()
        .without("middleMatching")
        .without("priority")
        .weigh(Arc::new(VersionPriorityWeigher))
});

pub trait LocalCargoTomlDependencyCompletionProvidersExt {
    /// The key naming the dependency a key-value of a specific dependency table or of an inline
    /// dependency table belongs to.
    fn get_dependency_key(&self) -> Option<TomlKeySegment>;
}

impl LocalCargoTomlDependencyCompletionProvidersExt for TomlKeyValue {
    fn get_dependency_key(&self) -> Option<TomlKeySegment> {
        todo!()
    }
}
