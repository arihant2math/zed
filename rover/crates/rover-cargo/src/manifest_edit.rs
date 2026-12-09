//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/CrateExt.kt

use rover_base::vfs::Vfs;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;
use rover_syntax::toml_syntax::{
    AnyTomlKeyValueOwner, TomlFile, TomlHeaderOwner, TomlKey, TomlKeyValue, TomlKeyValueOwner,
    TomlLiteral, TomlLiteralKind, TomlPsiFactory, TomlTable, TomlValue, parse_toml_file,
};

use crate::cargo::CargoConstants;
use crate::project::workspace::Package;

/// The element describing a dependency in `Cargo.toml`: either a `[dependencies.foo]` table or
/// the value of a `foo = ...` entry of the `[dependencies]` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DependencyElement {
    Table(TomlTable),
    Value(TomlValue),
}

/// The parsed `Cargo.toml` of `package`.
pub fn toml_file(vfs: &Vfs, package: &Package) -> Option<TomlFile> {
    let path = package.content_root().join(CargoConstants::MANIFEST_FILE);
    let file = vfs.find_file(&path)?;
    let text = file
        .read_text()
        .inspect_err(|error| tracing::warn!("Failed to read `{path}`: {error}"))
        .ok()?;
    Some(parse_toml_file(&text, file.file_id()))
}

pub fn find_dependency_element(
    file: &TomlFile,
    dependency_name: &str,
) -> Option<DependencyElement> {
    let table_key = |table: &TomlTable| table.header().and_then(|header| header.key());

    // [dependencies.foo]
    // version = "1.0.0"
    let dependency_table_key = format!("dependencies.{dependency_name}");
    if let Some(table) = file.tables().find(|table| {
        table_key(table).is_some_and(|key| key_string_value(&key) == dependency_table_key)
    }) {
        return Some(DependencyElement::Table(table));
    }

    // [dependencies.xxx]
    // name = "foo"
    // version = "1.0.0"
    if let Some(table) = file.tables().find(|table| {
        let Some(key) = table_key(table) else {
            return false;
        };
        let segments: Vec<_> = key.segments().collect();
        segments.len() > 1
            && segments[0].name().as_deref() == Some("dependencies")
            && has_name_entry(table, dependency_name)
    }) {
        return Some(DependencyElement::Table(table));
    }

    let dependencies_table = file.tables().find(|table| {
        table_key(table).is_some_and(|key| {
            let mut segments = key.segments();
            matches!(
                (segments.next(), segments.next()),
                (Some(segment), None) if segment.name().as_deref() == Some("dependencies")
            )
        })
    })?;

    // [dependencies]
    // foo = "1.0.0"
    // or
    // [dependencies]
    // foo = { version = "1.0.0" }
    if let Some(entry) = dependencies_table.entries().find(|entry| {
        entry_key_is(entry, dependency_name)
            && !matches!(entry.value(), Some(TomlValue::InlineTable(table)) if table.entries().any(|it| entry_key_is(&it, "name")))
    }) {
        return entry.value().map(DependencyElement::Value);
    }

    // [dependencies]
    // xxx = { name = "foo", version = "1.0.0" }
    dependencies_table
        .entries()
        .find(|entry| {
            matches!(entry.value(), Some(TomlValue::InlineTable(table)) if has_name_entry(&table, dependency_name))
        })
        .and_then(|entry| entry.value())
        .map(DependencyElement::Value)
}

pub fn find_dependency_features(file: &TomlFile, dependency_name: &str) -> Vec<String> {
    let Some(owner) = find_dependency_element(file, dependency_name).and_then(key_value_owner)
    else {
        return Vec::new();
    };
    owner
        .entries()
        .find(|entry| entry_key_is(entry, "features"))
        .map(|entry| array_string_values(entry.value()))
        .unwrap_or_default()
}

/// Adds the dependency `name` with version `version` to the `[dependencies]` section of
/// `cargo_toml` if the dependency doesn't exist yet. Otherwise, adds the missing `features` to
/// the dependency.
///
/// For example, for `name = "tokio"`, `version = "1.0.0"` and `features = ["full"]`, it inserts
///
/// ```toml
/// [dependencies]
/// tokio = { version = "1.0.0", features = ["full"] }
/// ```
pub fn add_cargo_dependency(
    cargo_toml: &TomlFile,
    name: &str,
    version: &str,
    features: &[String],
) -> TextEdit {
    let mut editor = SyntaxEditor::new(cargo_toml.syntax().clone());
    let features_array = format_features(features);

    match find_dependency_element(cargo_toml, name) {
        Some(DependencyElement::Table(table)) => {
            update_dependency_features(&mut editor, AnyTomlKeyValueOwner::Table(table), features)
        }
        Some(DependencyElement::Value(TomlValue::InlineTable(table))) => {
            update_dependency_features(
                &mut editor,
                AnyTomlKeyValueOwner::InlineTable(table),
                features,
            )
        }
        Some(DependencyElement::Value(TomlValue::Literal(literal))) => {
            let new_version = literal_string_value(&literal);
            let new_version = new_version.as_deref().unwrap_or(version);
            let Some(new_entry) = TomlPsiFactory::create_inline_table(&format!(
                " version = \"{new_version}\", features = {features_array} "
            )) else {
                return invalid_edit(name);
            };
            editor.replace(literal.syntax().clone(), new_entry.syntax().clone());
        }
        Some(DependencyElement::Value(TomlValue::Array(_))) | None => {
            let new_dependency = if features.is_empty() {
                format!("{name} = \"{version}\"")
            } else {
                format!("{name} = {{ version = \"{version}\", features = {features_array} }}")
            };
            let existing_dependencies = cargo_toml.tables().find(|table| {
                table
                    .header()
                    .and_then(|header| header.key())
                    .is_some_and(|key| key_string_value(&key) == "dependencies")
            });
            match existing_dependencies {
                Some(dependencies) => {
                    let (Some(newline), Some(new_dependency)) = (
                        TomlPsiFactory::create_newline(),
                        TomlPsiFactory::create_key_value(&new_dependency),
                    ) else {
                        return invalid_edit(name);
                    };
                    editor.append_child(dependencies.syntax(), newline);
                    editor.append_child(dependencies.syntax(), new_dependency.syntax().clone());
                }
                None => {
                    let new_table =
                        TomlPsiFactory::create_file(&format!("[dependencies]\n{new_dependency}"))
                            .tables()
                            .next();
                    let (Some(newline), Some(new_table)) =
                        (TomlPsiFactory::create_newline(), new_table)
                    else {
                        return invalid_edit(name);
                    };
                    editor.append_child(cargo_toml.syntax(), newline);
                    editor.append_child(cargo_toml.syntax(), new_table.syntax().clone());
                }
            }
        }
    }

    editor.finish_text_edit()
}

fn update_dependency_features(
    editor: &mut SyntaxEditor,
    table: AnyTomlKeyValueOwner,
    features: &[String],
) {
    let features_entry = table
        .entries()
        .find(|entry| entry_key_is(entry, "features"));
    let Some(features_entry) = features_entry else {
        let features_array = format_features(features);
        let Some(new_entry) =
            TomlPsiFactory::create_key_value_with_value("features", &features_array)
        else {
            tracing::error!("Failed to create `features = {features_array}`");
            return;
        };
        match &table {
            AnyTomlKeyValueOwner::InlineTable(inline_table) => {
                let new_table = inline_table
                    .entries()
                    .chain([new_entry])
                    .map(|entry| {
                        let key = entry.key().map(|it| it.syntax().text()).unwrap_or_default();
                        let value = entry
                            .value()
                            .map(|it| it.syntax().text())
                            .unwrap_or_default();
                        format!("{key} = {value}")
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                match TomlPsiFactory::create_inline_table(&format!(" {new_table} ")) {
                    Some(new_inline_table) => editor.replace(
                        inline_table.syntax().clone(),
                        new_inline_table.syntax().clone(),
                    ),
                    None => tracing::error!("Failed to create inline table `{{ {new_table} }}`"),
                }
            }
            AnyTomlKeyValueOwner::Table(_) | AnyTomlKeyValueOwner::ArrayTable(_) => {
                let Some(newline) = TomlPsiFactory::create_newline() else {
                    return;
                };
                editor.append_child(table.syntax(), newline);
                editor.append_child(table.syntax(), new_entry.syntax().clone());
            }
        }
        return;
    };

    let mut new_features = array_string_values(features_entry.value());
    for feature in features {
        if !new_features.contains(feature) {
            new_features.push(feature.clone());
        }
    }
    let new_features_array = format_features(&new_features);
    match TomlPsiFactory::create_key_value_with_value("features", &new_features_array) {
        Some(new_entry) => {
            editor.replace(features_entry.syntax().clone(), new_entry.syntax().clone())
        }
        None => tracing::error!("Failed to create `features = {new_features_array}`"),
    }
}

fn invalid_edit(name: &str) -> TextEdit {
    tracing::error!("Failed to create a `Cargo.toml` entry for dependency `{name}`");
    TextEdit::default()
}

fn key_value_owner(element: DependencyElement) -> Option<AnyTomlKeyValueOwner> {
    match element {
        DependencyElement::Table(table) => Some(AnyTomlKeyValueOwner::Table(table)),
        DependencyElement::Value(TomlValue::InlineTable(table)) => {
            Some(AnyTomlKeyValueOwner::InlineTable(table))
        }
        DependencyElement::Value(TomlValue::Literal(_) | TomlValue::Array(_)) => None,
    }
}

fn format_features(features: &[String]) -> String {
    let features: Vec<String> = features.iter().map(|it| format!("\"{it}\"")).collect();
    format!("[{}]", features.join(", "))
}

/// The dotted key with quotes removed, e.g. `dependencies.foo`.
fn key_string_value(key: &TomlKey) -> String {
    key.segments()
        .map(|segment| segment.name().unwrap_or_default())
        .collect::<Vec<_>>()
        .join(".")
}

fn entry_key_is(entry: &TomlKeyValue, name: &str) -> bool {
    entry
        .key()
        .is_some_and(|key| key_string_value(&key) == name)
}

fn literal_string_value(literal: &TomlLiteral) -> Option<String> {
    match literal.kind()? {
        TomlLiteralKind::String(string) => string.value(),
        _ => None,
    }
}

fn value_string_value(value: &TomlValue) -> Option<String> {
    match value {
        TomlValue::Literal(literal) => literal_string_value(literal),
        TomlValue::Array(_) | TomlValue::InlineTable(_) => None,
    }
}

/// Whether `owner` has the entry `name = "<dependency_name>"`.
fn has_name_entry(owner: &impl TomlKeyValueOwner, dependency_name: &str) -> bool {
    owner.entries().any(|entry| {
        entry_key_is(&entry, "name")
            && entry
                .value()
                .and_then(|value| value_string_value(&value))
                .as_deref()
                == Some(dependency_name)
    })
}

fn array_string_values(value: Option<TomlValue>) -> Vec<String> {
    match value {
        Some(TomlValue::Array(array)) => array
            .elements()
            .filter_map(|element| value_string_value(&element))
            .collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use rover_base::ids::FileId;

    use super::*;

    const TOKIO_FEATURES: [&str; 3] = ["rt", "rt-multi-thread", "macros"];

    const PACKAGE: &str =
        "[package]\nname = \"rustsandbox\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";

    fn parse(text: &str) -> TomlFile {
        parse_toml_file(text, FileId(0))
    }

    fn check_add_tokio(before: &str, after: &str) {
        let file = parse(&format!("{PACKAGE}{before}"));
        let features = TOKIO_FEATURES.map(str::to_owned);
        let edit = add_cargo_dependency(&file, "tokio", "1.0.0", &features);
        assert_eq!(
            edit.apply(&file.syntax().text()),
            format!("{PACKAGE}{after}")
        );
    }

    #[test]
    fn add_dependency_without_dependencies_table() {
        let file = parse(PACKAGE.trim_end());
        let features = TOKIO_FEATURES.map(str::to_owned);
        let edit = add_cargo_dependency(&file, "tokio", "1.0.0", &features);
        assert_eq!(
            edit.apply(PACKAGE.trim_end()),
            format!(
                "{}\n[dependencies]\ntokio = {{ version = \"1.0.0\", features = [\"rt\", \"rt-multi-thread\", \"macros\"] }}",
                PACKAGE.trim_end()
            )
        );
    }

    #[test]
    fn add_dependency_to_empty_dependencies() {
        check_add_tokio(
            "\n[dependencies]",
            "\n[dependencies]\ntokio = { version = \"1.0.0\", features = [\"rt\", \"rt-multi-thread\", \"macros\"] }",
        );
    }

    #[test]
    fn add_dependency_after_other_dependencies() {
        check_add_tokio(
            "\n[dependencies]\nrand = \"1.0.0\"\n",
            "\n[dependencies]\nrand = \"1.0.0\"\ntokio = { version = \"1.0.0\", features = [\"rt\", \"rt-multi-thread\", \"macros\"] }\n",
        );
    }

    #[test]
    fn add_dependency_without_features() {
        let file = parse("[dependencies]\nrand = \"1.0.0\"");
        let edit = add_cargo_dependency(&file, "tokio", "1.0.0", &[]);
        assert_eq!(
            edit.apply("[dependencies]\nrand = \"1.0.0\""),
            "[dependencies]\nrand = \"1.0.0\"\ntokio = \"1.0.0\""
        );
    }

    #[test]
    fn add_features_to_version_literal() {
        check_add_tokio(
            "\n[dependencies]\ntokio = \"1.2.9\"\n",
            "\n[dependencies]\ntokio = { version = \"1.2.9\", features = [\"rt\", \"rt-multi-thread\", \"macros\"] }\n",
        );
    }

    #[test]
    fn add_missing_features_preserving_order() {
        check_add_tokio(
            "\n[dependencies]\ntokio = { version = \"1.2.9\", features = [\"fs\", \"rt-multi-thread\", \"rt\"] }\n",
            "\n[dependencies]\ntokio = { version = \"1.2.9\", features = [\"fs\", \"rt-multi-thread\", \"rt\", \"macros\"] }\n",
        );
    }

    #[test]
    fn add_features_to_dependency_table() {
        check_add_tokio(
            "\n[dependencies]\n[dependencies.tokio]\nversion = \"1.0.0\"\n",
            "\n[dependencies]\n[dependencies.tokio]\nversion = \"1.0.0\"\nfeatures = [\"rt\", \"rt-multi-thread\", \"macros\"]\n",
        );
        check_add_tokio(
            "\n[dependencies.xxx]\nname = \"tokio\"\nversion = \"1.0.0\"\nfeatures = [\"fs\", \"rt\"]\n",
            "\n[dependencies.xxx]\nname = \"tokio\"\nversion = \"1.0.0\"\nfeatures = [\"fs\", \"rt\", \"rt-multi-thread\", \"macros\"]\n",
        );
    }

    #[test]
    fn add_features_to_named_dependencies() {
        check_add_tokio(
            "\n[dependencies]\nxxx = { name = \"tokio\", version = \"1.2.9\", features = [\"fs\"] }\n",
            "\n[dependencies]\nxxx = { name = \"tokio\", version = \"1.2.9\", features = [\"fs\", \"rt\", \"rt-multi-thread\", \"macros\"] }\n",
        );
        check_add_tokio(
            "\n[dependencies]\ntokio = { name = \"serde\", version = \"0.0.0\" }\nserde = { name = \"tokio\", version = \"1.2.9\" }\n",
            "\n[dependencies]\ntokio = { name = \"serde\", version = \"0.0.0\" }\nserde = { name = \"tokio\", version = \"1.2.9\", features = [\"rt\", \"rt-multi-thread\", \"macros\"] }\n",
        );
    }

    #[test]
    fn full_features_are_kept() {
        let text = format!(
            "{PACKAGE}\n[dependencies]\ntokio = {{ version = \"1.2.9\", features = [\"full\"] }}\n"
        );
        let file = parse(&text);
        assert_eq!(find_dependency_features(&file, "tokio"), vec!["full"]);
        let edit = add_cargo_dependency(&file, "tokio", "1.0.0", &[]);
        assert_eq!(edit.apply(&text), text);
    }

    #[test]
    fn find_features() {
        let file = parse(
            "[dependencies]\nfoo = \"1\"\nbar = { version = \"1\", features = [\"a\", 'b', 1] }\n\
             baz_renamed = { package = \"baz\", name = \"baz\", features = [\"c\"] }\n\
             [dependencies.qux]\nfeatures = [\"d\"]\n",
        );
        assert_eq!(find_dependency_features(&file, "foo"), Vec::<String>::new());
        assert_eq!(find_dependency_features(&file, "bar"), vec!["a", "b"]);
        assert_eq!(find_dependency_features(&file, "baz"), vec!["c"]);
        assert_eq!(find_dependency_features(&file, "qux"), vec!["d"]);
        assert_eq!(
            find_dependency_features(&file, "missing"),
            Vec::<String>::new()
        );
        assert!(matches!(
            find_dependency_element(&file, "qux"),
            Some(DependencyElement::Table(_))
        ));
        assert!(matches!(
            find_dependency_element(&file, "foo"),
            Some(DependencyElement::Value(TomlValue::Literal(_)))
        ));
    }
}
