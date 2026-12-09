//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/CargoCrateDocLineMarkerProvider.kt

use std::fmt::Write;

use rover_base::bundle::RsBundle;
use rover_base::icons::{RsIcon, RsIcons};
use rover_cargo::cargo::CargoConstants;
use rover_db::RoverDb;
use rover_ide::docs::get_external_documentation_base_url;
use rover_ide::framework::GutterIconAlignment;
use rover_ide::line_markers::{
    GutterIconNavigationHandler, RsLineMarkerInfo, RsLineMarkerInfoUtils,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::{
    TomlHeaderOwner, TomlKeySegment, TomlKeyValue, TomlKeyValueOwner, TomlSyntaxKind, TomlTable,
    TomlTableHeader, TomlValue,
};

use crate::toml::util::{
    UtilTomlKeySegmentExt, UtilTomlTableHeaderExt, UtilTomlValueExt, toml_plugin_is_abi_compatible,
};

/// Provides dependencies in `Cargo.toml` with gutter icons that open their documentation on
/// docs.rs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CargoCrateDocLineMarkerProvider;

impl CargoCrateDocLineMarkerProvider {
    pub fn name(&self) -> String {
        RsBundle::message("gutter.rust.open.documentation.toml.name", &[])
    }

    pub fn icon(&self) -> RsIcon {
        RsIcons::DOCS_MARK
    }

    pub fn get_line_marker_info(
        &self,
        _db: &RoverDb,
        _element: &SyntaxElement,
    ) -> Option<RsLineMarkerInfo> {
        None
    }

    pub fn collect_slow_line_markers(
        &self,
        db: &RoverDb,
        elements: &[SyntaxElement],
    ) -> Vec<RsLineMarkerInfo> {
        let mut result = Vec::new();
        if !toml_plugin_is_abi_compatible() {
            return result;
        }
        let Some(first_element) = elements.first() else {
            return result;
        };
        let is_manifest = first_element
            .file_id()
            .and_then(|file_id| db.file_path(file_id))
            .is_some_and(|path| {
                path.name()
                    .eq_ignore_ascii_case(CargoConstants::MANIFEST_FILE)
            });
        if !is_manifest {
            return result;
        }

        for element in elements {
            let Some(parent) = element.parent() else {
                continue;
            };
            if let Some(segment) = TomlKeySegment::cast(parent.clone()) {
                let Some(key_value) = segment
                    .syntax()
                    .parent()
                    .and_then(|key| key.parent())
                    .and_then(TomlKeyValue::cast)
                else {
                    continue;
                };
                let Some(table) = key_value.syntax().parent().and_then(TomlTable::cast) else {
                    continue;
                };
                if !table
                    .header()
                    .is_some_and(|header| header.is_dependency_list_header())
                {
                    continue;
                }
                let has_other_children = segment
                    .syntax()
                    .first_child_or_token()
                    .is_some_and(|first| first.next_sibling_or_token().is_some());
                if has_other_children {
                    continue;
                }
                let (Some(pkg_version), Some(pkg_name)) = (
                    key_value_version(&key_value),
                    key_value_crate_name(&key_value),
                ) else {
                    continue;
                };
                result.push(Self::gen_line_marker_info(element, &pkg_name, &pkg_version));
            } else if element.kind() == TomlSyntaxKind::L_BRACKET.raw() {
                let Some(header) = TomlTableHeader::cast(parent) else {
                    continue;
                };
                let names: Vec<TomlKeySegment> = header
                    .key()
                    .map(|key| key.segments().collect())
                    .unwrap_or_default();
                let is_dependency_table = names
                    .len()
                    .checked_sub(2)
                    .is_some_and(|index| names[index].is_dependency_key());
                if !is_dependency_table {
                    continue;
                }
                let Some(table) = header.syntax().parent().and_then(TomlTable::cast) else {
                    continue;
                };
                let Some(pkg_version) =
                    find_entry_value(&table, "version").and_then(|value| value.string_value())
                else {
                    continue;
                };
                let Some(pkg_name) = names.last().and_then(|segment| segment.name()) else {
                    continue;
                };
                result.push(Self::gen_line_marker_info(element, &pkg_name, &pkg_version));
            }
        }
        result
    }

    fn gen_line_marker_info(anchor: &SyntaxElement, name: &str, version: &str) -> RsLineMarkerInfo {
        let url_version = match version.chars().next() {
            None => "*".to_owned(),
            Some(first) if first.is_numeric() => format!("^{version}"),
            Some(_) => version.to_owned(),
        };

        let base_url = get_external_documentation_base_url();
        let url = format!("{base_url}{name}/{}", encode_uri_component(&url_version));
        RsLineMarkerInfoUtils::create(
            anchor.text_range(),
            RsIcons::DOCS_MARK,
            Some(GutterIconNavigationHandler::OpenUrl(url)),
            GutterIconAlignment::Left,
            || {
                RsBundle::message(
                    "gutter.rust.open.documentation.for",
                    &[&format!("{name}@{url_version}")],
                )
            },
        )
    }
}

/// The text of the key.
fn key_value_name(key_value: &TomlKeyValue) -> Option<String> {
    key_value.key().map(|key| key.syntax().text())
}

/// The value of the first entry of `owner` named `name`.
fn find_entry_value(owner: &impl TomlKeyValueOwner, name: &str) -> Option<TomlValue> {
    owner
        .entries()
        .find(|entry| key_value_name(entry).as_deref() == Some(name))
        .and_then(|entry| entry.value())
}

/// The name of the crate the dependency entry refers to, respecting `package = "..."`.
fn key_value_crate_name(key_value: &TomlKeyValue) -> Option<String> {
    let single_segment_name = || {
        let mut segments = key_value.key()?.segments();
        let segment = segments.next()?;
        match segments.next() {
            None => segment.name(),
            Some(_) => None,
        }
    };
    match key_value.value() {
        Some(TomlValue::InlineTable(table)) => find_entry_value(&table, "package")
            .and_then(|value| value.string_value())
            .or_else(single_segment_name),
        _ => single_segment_name(),
    }
}

/// The version requirement of the dependency entry.
fn key_value_version(key_value: &TomlKeyValue) -> Option<String> {
    match key_value.value()? {
        value @ TomlValue::Literal(_) => value.string_value(),
        TomlValue::InlineTable(table) => {
            find_entry_value(&table, "version").and_then(|value| value.string_value())
        }
        TomlValue::Array(_) => None,
    }
}

/// `encodeURIComponent`: everything except `A-Z a-z 0-9 - _ . ! ~ * ' ( )` is percent-encoded.
fn encode_uri_component(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            result.push(char::from(byte));
        } else {
            let _ = write!(result, "%{byte:02X}");
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_component_encoding() {
        assert_eq!(encode_uri_component("^1.0, <2"), "%5E1.0%2C%20%3C2");
    }
}
