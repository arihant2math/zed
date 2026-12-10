//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/LocalCargoTomlDependencyCompletionProviders.kt

use std::iter;
use std::sync::{Arc, LazyLock};

use rover_base::experiments::RsExperiments;
use rover_base::icons::RsIcons;
use rover_base::openapiext::is_feature_enabled;
use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_ide::completion::lookup_elements::LookupElementsInsertionContextExt;
use rover_ide::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, CompletionSorter, InsertHandler,
    InsertionContext, LookupElement, LookupElementWeigher,
};
use rover_ide::framework::prefix_matcher::CamelHumpMatcher;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::pattern::ProcessingContext;
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::{
    TomlHeaderOwner, TomlInlineTable, TomlKeySegment, TomlKeyValue, TomlKeyValueOwner, TomlSyntaxKind,
    TomlTable,
};

use crate::completion::cargo_dependencies_prefix_matcher::CargoDependenciesPrefixMatcher;
use crate::completion::toml_key_value_completion_provider_base::TomlKeyValueCompletionProviderBase;
use crate::crates::local::{CargoRegistryCrateVersion, CratesLocalIndexService};
use crate::toml::util::StringValueInsertionHandler;

/// Completes dependencies and their versions from the local crates index.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalCargoTomlDependencyCompletionProvider;

impl TomlKeyValueCompletionProviderBase for LocalCargoTomlDependencyCompletionProvider {
    fn complete_key(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        key_value: &TomlKeyValue,
        result: &mut CompletionResultSet,
    ) {
        let Some(prefix) = single_segment_original_text(parameters, key_value) else {
            return;
        };
        let Ok(crate_names) = <dyn CratesLocalIndexService>::get_instance(db).get_all_crate_names()
        else {
            return;
        };

        let insert_handler: Arc<dyn InsertHandler> =
            Arc::new(KeyInsertHandlerWithCompletion::default());
        let matcher = CargoDependenciesPrefixMatcher::new(prefix);
        let mut result = result.with_prefix_matcher(matcher.prefix());
        for crate_name in crate_names {
            if !matcher.prefix_matches(&crate_name) {
                continue;
            }
            let priority = -(crate_name.len() as f64);
            result.add_matched_element(
                LookupElement::create(crate_name)
                    .with_icon(RsIcons::CRATE)
                    .with_shared_insert_handler(insert_handler.clone())
                    .with_priority(priority),
            );
        }
    }

    fn complete_value(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        key_value: &TomlKeyValue,
        result: &mut CompletionResultSet,
    ) {
        let Some(name) = single_segment_original_text(parameters, key_value) else {
            return;
        };
        add_crate_version_completions(db, &name, key_value, result);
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
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let Some(key_segment) = parameters.position.parent().and_then(TomlKeySegment::cast) else {
            return;
        };
        let Some(prefix) = original_text(parameters, &key_segment) else {
            return;
        };
        let Ok(crate_names) = <dyn CratesLocalIndexService>::get_instance(db).get_all_crate_names()
        else {
            return;
        };

        let table_is_empty = key_segment
            .syntax()
            .ancestors()
            .skip(1)
            .find_map(TomlTable::cast)
            .map(|table| table.entries().next().is_none());
        let insert_handler: Arc<dyn InsertHandler> = Arc::new(
            move |context: &mut InsertionContext<'_>, _: &LookupElement| {
                if table_is_empty != Some(true) {
                    return;
                }
                let offset = context.selection_end_offset() + TextSize::from(1);
                insert_string(context, offset, "\nversion = \"\"");
                context.editor.move_caret_relatively(13);
            },
        );

        let matcher = CargoDependenciesPrefixMatcher::new(prefix);
        let mut result = result.with_prefix_matcher(matcher.prefix());
        for variant in crate_names {
            if !matcher.prefix_matches(&variant) {
                continue;
            }
            result.add_matched_element(
                LookupElement::create(variant)
                    .with_icon(RsIcons::CRATE)
                    .with_shared_insert_handler(insert_handler.clone()),
            );
        }
    }
}

/// Completes the `version` key of a specific dependency and its versions from the local
/// crates index.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalCargoTomlSpecificDependencyVersionCompletionProvider;

impl TomlKeyValueCompletionProviderBase
    for LocalCargoTomlSpecificDependencyVersionCompletionProvider
{
    fn complete_key(
        &self,
        _db: &RoverDb,
        _parameters: &CompletionParameters,
        _key_value: &TomlKeyValue,
        result: &mut CompletionResultSet,
    ) {
        result.add_element(
            LookupElement::create("version")
                .with_insert_handler(KeyInsertHandlerWithCompletion::default()),
        );
    }

    fn complete_value(
        &self,
        db: &RoverDb,
        _parameters: &CompletionParameters,
        key_value: &TomlKeyValue,
        result: &mut CompletionResultSet,
    ) {
        if key_name(key_value).as_deref() != Some("version") {
            return;
        }
        let Some(dependency_name_key) = key_value.get_dependency_key() else {
            return;
        };
        add_crate_version_completions(db, &dependency_name_key.syntax().text(), key_value, result);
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
        let default_key_insert_handler: Arc<dyn InsertHandler> =
            Arc::new(KeyInsertHandlerWithCompletion::default());
        let dependency_keys: Vec<(&'static str, Arc<dyn InsertHandler>)> = vec![
            ("branch", default_key_insert_handler.clone()),
            (
                "default-features",
                Arc::new(KeyInsertHandlerWithCompletion::new(" = ", 3)),
            ),
            (
                "features",
                Arc::new(KeyInsertHandlerWithCompletion::new(" = []", 4)),
            ),
            ("git", default_key_insert_handler.clone()),
            (
                "optional",
                Arc::new(KeyInsertHandlerWithCompletion::new(" = ", 3)),
            ),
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
        _db: &RoverDb,
        _parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        for (key, insert_handler) in &self.dependency_keys {
            result.add_element(
                LookupElement::create(*key).with_shared_insert_handler(insert_handler.clone()),
            );
        }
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
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        if !is_feature_enabled(RsExperiments::CRATES_LOCAL_INDEX) {
            return;
        }

        let Some(key_value) = parameters
            .position
            .parent()
            .and_then(|parent| parent.parent())
            .and_then(TomlKeyValue::cast)
        else {
            return;
        };
        let Some(dependency_name_key) = key_value
            .syntax()
            .parent()
            .and_then(|table| table.parent())
            .and_then(TomlKeyValue::cast)
            .and_then(|dependency| dependency.key())
        else {
            return;
        };
        add_crate_version_completions(db, &dependency_name_key.syntax().text(), &key_value, result);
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
    fn handle_insert(&self, context: &mut InsertionContext<'_>, _item: &LookupElement) {
        let already_has_value = context.next_char_is('=');

        if !already_has_value {
            let offset = context.selection_end_offset();
            insert_string(context, offset, &self.inserted_value);
        }

        context.editor.move_caret_relatively(self.caret_shift);
    }
}

fn insert_string(context: &mut InsertionContext<'_>, offset: TextSize, text: &str) {
    if let Err(error) = context.editor.insert_string(offset, text) {
        tracing::error!("failed to insert `{text}` after a completion item: {error:?}");
    }
}

/// The node of the original file that `node`, a node of the file copy completion runs on, is a
/// copy of, IntelliJ's `CompletionUtil.getOriginalElement`. `None` if it has no counterpart.
fn original_node<N: AstNode>(parameters: &CompletionParameters, node: &N) -> Option<N> {
    let original_file = &parameters.original_file;
    let copy_len = i64::from(u32::from(node.syntax().root().text_range().len()));
    let original_len = i64::from(u32::from(original_file.text_range().len()));
    let shift = copy_len - original_len;
    let offset = parameters.offset;
    let translate = |copy_offset: TextSize| -> Option<TextSize> {
        if copy_offset <= offset {
            return Some(copy_offset);
        }
        let translated = u32::try_from(i64::from(u32::from(copy_offset)) - shift).ok()?;
        Some(TextSize::new(translated).max(offset))
    };
    let range = node.syntax().text_range();
    let (start, end) = (translate(range.start())?, translate(range.end())?);
    if start >= end {
        return None;
    }
    let range = TextRange::new(start, end);
    original_file
        .token_at_offset(start)
        .right_biased()?
        .parent_ancestors()
        .take_while(|it| it.text_range().start() == start && it.text_range().end() <= end)
        .find(|it| it.kind() == node.syntax().kind() && it.text_range() == range)
        .and_then(N::cast)
}

/// The text of the original element of `segment`.
fn original_text(parameters: &CompletionParameters, segment: &TomlKeySegment) -> Option<String> {
    original_node(parameters, segment).map(|original| original.syntax().text().to_string())
}

/// The text of the original of the only segment of the key of `key_value`.
fn single_segment_original_text(
    parameters: &CompletionParameters,
    key_value: &TomlKeyValue,
) -> Option<String> {
    let mut segments = key_value.key()?.segments();
    let segment = segments.next()?;
    if segments.next().is_some() {
        return None;
    }
    original_text(parameters, &segment)
}

/// The dotted name of the key of `key_value`.
fn key_name(key_value: &TomlKeyValue) -> Option<String> {
    let names = key_value
        .key()?
        .segments()
        .map(|segment| segment.name())
        .collect::<Option<Vec<_>>>()?;
    Some(names.join("."))
}

fn add_crate_version_completions(
    db: &RoverDb,
    crate_name: &str,
    key_value: &TomlKeyValue,
    result: &mut CompletionResultSet,
) {
    let Ok(Some(registry_crate)) =
        <dyn CratesLocalIndexService>::get_instance(db).get_crate(crate_name)
    else {
        return;
    };
    let elements = make_version_completions(&registry_crate.sorted_versions(), key_value);
    result
        .with_relevance_sorter(VERSIONS_SORTER.clone())
        .add_all_elements(elements);
}

fn make_version_completions(
    sorted_versions: &[CargoRegistryCrateVersion],
    key_value: &TomlKeyValue,
) -> Vec<LookupElement> {
    sorted_versions
        .iter()
        .enumerate()
        .map(|(index, variant)| {
            let element = LookupElement::create(variant.version.as_str())
                .with_insert_handler(StringValueInsertionHandler::new(key_value.clone()));
            let element = if variant.is_yanked {
                element.with_tail_text(" yanked", false)
            } else {
                element
            };
            element.with_priority(index as f64)
        })
        .collect()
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

fn prev_non_whitespace_sibling(element: &SyntaxElement) -> Option<SyntaxElement> {
    iter::successors(
        element.prev_sibling_or_token(),
        SyntaxElement::prev_sibling_or_token,
    )
    .find(|it| it.kind() != TomlSyntaxKind::WHITESPACE.raw())
}

impl LocalCargoTomlDependencyCompletionProvidersExt for TomlKeyValue {
    fn get_dependency_key(&self) -> Option<TomlKeySegment> {
        let parent = self.syntax().parent()?;
        let table_dependency = TomlTable::cast(parent.clone())
            .and_then(|table| table.header())
            .and_then(|header| header.key())
            .and_then(|key| key.segments().last());
        let dependency = table_dependency.or_else(|| {
            TomlInlineTable::cast(parent.clone())?;
            let key = prev_non_whitespace_sibling(&SyntaxElement::from(parent))?;
            prev_non_whitespace_sibling(&key)?
                .into_node()?
                .children()
                .find_map(TomlKeySegment::cast)
        });
        if dependency.is_none() {
            tracing::error!(
                "key-values outside of `TomlTable` and `TomlInlineTable` have no dependency key"
            );
        }
        dependency
    }
}
