//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/CratesIoCargoTomlDependencyCompletionProviders.kt

use rover_base::text::TextSize;
use rover_db::RoverDb;
use rover_ide::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertionContext, LookupElement,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::pattern::ProcessingContext;
use rover_syntax::toml_syntax::{TomlKeySegment, TomlKeyValue, TomlKeyValueOwner, TomlTable};

use crate::completion::crates_io_api::{CrateDescription, get_crate_last_version, search_crate};
use crate::completion::local_cargo_toml_dependency_completion_providers::LocalCargoTomlDependencyCompletionProvidersExt;
use crate::completion::toml_key_value_completion_provider_base::TomlKeyValueCompletionProviderBase;
use crate::toml::util::StringValueInsertionHandler;

/// The only segment of the key of `key_value`.
fn single_key_segment(key_value: &TomlKeyValue) -> Option<TomlKeySegment> {
    let mut segments = key_value.key()?.segments();
    let segment = segments.next()?;
    segments.next().is_none().then_some(segment)
}

fn version_element(version: String, key_value: &TomlKeyValue) -> LookupElement {
    LookupElement::create(version)
        .with_insert_handler(StringValueInsertionHandler::new(key_value.clone()))
}

/// Completes dependencies with their latest crates.io versions, see
/// `CargoTomlPsiPattern::in_dependency_key_value`.
#[derive(Debug, Clone, Copy, Default)]
pub struct CratesIoCargoTomlDependencyCompletionProvider;

impl TomlKeyValueCompletionProviderBase for CratesIoCargoTomlDependencyCompletionProvider {
    fn complete_key(
        &self,
        db: &RoverDb,
        _parameters: &CompletionParameters,
        key_value: &TomlKeyValue,
        result: &mut CompletionResultSet,
    ) {
        let Some(key) = single_key_segment(key_value) else {
            return;
        };
        let variants = search_crate(db, &key);
        result.add_all_elements(
            variants
                .iter()
                .map(|it| LookupElement::create(it.dependency_line())),
        );
    }

    fn complete_value(
        &self,
        db: &RoverDb,
        _parameters: &CompletionParameters,
        key_value: &TomlKeyValue,
        result: &mut CompletionResultSet,
    ) {
        let Some(key) = single_key_segment(key_value) else {
            return;
        };
        let Some(version) = get_crate_last_version(db, &key) else {
            return;
        };
        result.add_element(version_element(version, key_value));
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
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let Some(key) = parameters.position.parent().and_then(TomlKeySegment::cast) else {
            return;
        };
        let variants = search_crate(db, &key);

        result.add_all_elements(
            variants
                .into_iter()
                .map(|variant| header_element(&key, variant)),
        );
    }
}

fn header_element(key: &TomlKeySegment, variant: CrateDescription) -> LookupElement {
    let key = key.clone();
    LookupElement::create(variant.name.as_str())
        .with_presentable_text(variant.dependency_line())
        .with_insert_handler(
            move |context: &mut InsertionContext<'_>, _: &LookupElement| {
                let Some(table) = key.syntax().ancestors().skip(1).find_map(TomlTable::cast) else {
                    return;
                };
                if table.entries().next().is_none() {
                    let offset = context.selection_end_offset() + TextSize::new(1);
                    let text = format!("\nversion = \"{}\"", variant.max_version);
                    if let Err(error) = context.editor.insert_string(offset, &text) {
                        tracing::error!("failed to insert the version of a dependency: {error:?}");
                    }
                }
            },
        )
}

/// Completes the version of a specific dependency, see
/// `CargoTomlPsiPattern::in_specific_dependency_key_value`.
#[derive(Debug, Clone, Copy, Default)]
pub struct CratesIoCargoTomlSpecificDependencyVersionCompletionProvider;

impl TomlKeyValueCompletionProviderBase
    for CratesIoCargoTomlSpecificDependencyVersionCompletionProvider
{
    fn complete_key(
        &self,
        db: &RoverDb,
        _parameters: &CompletionParameters,
        key_value: &TomlKeyValue,
        result: &mut CompletionResultSet,
    ) {
        let key = if key_value.value().is_some() {
            "version".to_owned()
        } else {
            let Some(dependency_name_key) = key_value.get_dependency_key() else {
                return;
            };
            let Some(version) = get_crate_last_version(db, &dependency_name_key) else {
                return;
            };
            format!("version = \"{version}\"")
        };
        result.add_element(LookupElement::create(key));
    }

    fn complete_value(
        &self,
        db: &RoverDb,
        _parameters: &CompletionParameters,
        key_value: &TomlKeyValue,
        result: &mut CompletionResultSet,
    ) {
        let Some(dependency_name_key) = key_value.get_dependency_key() else {
            return;
        };
        let Some(version) = get_crate_last_version(db, &dependency_name_key) else {
            return;
        };
        result.add_element(version_element(version, key_value));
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
