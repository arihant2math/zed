//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/CargoCrateDocLineMarkerProvider.kt

use rover_base::bundle::RsBundle;
use rover_base::icons::{RsIcon, RsIcons};
use rover_db::RoverDb;
use rover_ide::line_markers::RsLineMarkerInfo;
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::TomlKeyValue;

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
        todo!()
    }

    fn gen_line_marker_info(anchor: &SyntaxElement, name: &str, version: &str) -> RsLineMarkerInfo {
        todo!()
    }
}

/// The text of the key.
fn key_value_name(key_value: &TomlKeyValue) -> Option<String> {
    todo!()
}

/// The name of the crate the dependency entry refers to, respecting `package = "..."`.
fn key_value_crate_name(key_value: &TomlKeyValue) -> Option<String> {
    todo!()
}

/// The version requirement of the dependency entry.
fn key_value_version(key_value: &TomlKeyValue) -> Option<String> {
    todo!()
}
