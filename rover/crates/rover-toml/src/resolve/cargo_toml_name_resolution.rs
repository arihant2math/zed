//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/resolve/CargoTomlNameResolution.kt

use std::vec;

use rover_syntax::ast_traits::AstNode;
use rover_syntax::toml_syntax::{TomlFile, TomlKeySegment};

pub trait CargoTomlNameResolutionExt {
    /// The key segments declaring the feature `feature_name`.
    fn resolve_feature(&self, feature_name: &str, dep_only: bool) -> Vec<TomlKeySegment>;

    /// The key segments declaring features: the keys of `[features]` (unless `dep_only`)
    /// and the optional dependencies that aren't declared as explicit features.
    fn all_features(&self, dep_only: bool) -> vec::IntoIter<TomlKeySegment>;
}

impl CargoTomlNameResolutionExt for TomlFile {
    fn resolve_feature(&self, feature_name: &str, dep_only: bool) -> Vec<TomlKeySegment> {
        self.all_features(dep_only)
            .filter(|feature| feature.syntax().text() == feature_name)
            .collect()
    }

    fn all_features(&self, dep_only: bool) -> vec::IntoIter<TomlKeySegment> {
        todo!()
    }
}
