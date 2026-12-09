//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/resolve/CargoTomlNameResolution.kt

use std::vec;

use rover_syntax::ast_traits::AstNode;
use rover_syntax::toml_syntax::{
    TomlFile, TomlHeaderOwner, TomlKey, TomlKeySegment, TomlKeyValueOwner, TomlLiteralKind,
    TomlValue,
};
use rustc_hash::FxHashSet;

use crate::toml::util::{UtilTomlFileExt, UtilTomlKeyValueOwnerExt, UtilTomlTableHeaderExt};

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
        let mut explicit_features: FxHashSet<String> = FxHashSet::default();
        let mut features = Vec::new();
        for table in self.table_list() {
            let Some(header) = table.header() else {
                continue;
            };
            if header.is_feature_list_header() && !dep_only {
                // [features]
                for entry in table.entries() {
                    let Some(key) = entry.key().and_then(single_segment) else {
                        continue;
                    };
                    if let Some(name) = key.name() {
                        explicit_features.insert(name);
                    }
                    features.push(key);
                }
            } else if header.is_dependency_list_header() {
                // Optional dependencies are features too:
                // [dependencies]
                // bar = { version = "*", optional = true }
                for entry in table.entries() {
                    let is_optional = match entry.value() {
                        Some(TomlValue::InlineTable(value)) => {
                            value.get_value_with_key("optional").and_then(as_boolean) == Some(true)
                        }
                        _ => false,
                    };
                    if !is_optional {
                        continue;
                    }
                    if let Some(key) = entry.key().and_then(single_segment)
                        && !explicit_features.contains(&key.name().unwrap_or_default())
                    {
                        features.push(key);
                    }
                }
            } else if header.is_specific_dependency_table_header() {
                // [dependencies.bar]
                // version = "*"
                // optional = true
                if table.get_value_with_key("optional").and_then(as_boolean) == Some(true)
                    && let Some(last_key) = header.key().and_then(|key| key.segments().last())
                    && !explicit_features.contains(&last_key.name().unwrap_or_default())
                {
                    features.push(last_key);
                }
            }
        }
        features.into_iter()
    }
}

fn single_segment(key: TomlKey) -> Option<TomlKeySegment> {
    let mut segments = key.segments();
    let segment = segments.next()?;
    segments.next().is_none().then_some(segment)
}

fn as_boolean(value: TomlValue) -> Option<bool> {
    match value {
        TomlValue::Literal(literal) => match literal.kind()? {
            TomlLiteralKind::Boolean(boolean) => Some(boolean.value()),
            _ => None,
        },
        TomlValue::Array(_) | TomlValue::InlineTable(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use rover_syntax::toml_syntax::TomlPsiFactory;

    use super::*;

    fn features(text: &str, dep_only: bool) -> Vec<String> {
        TomlPsiFactory::create_file(text)
            .all_features(dep_only)
            .map(|feature| feature.name().unwrap())
            .collect()
    }

    const MANIFEST: &str = r#"
[dependencies]
before = { version = "1", optional = true }
explicit = { version = "1", optional = true }
required = "1"

[features]
foo = []
explicit = ["dep:explicit"]

[dependencies.after]
optional = true

[dev-dependencies.dev]
optional = false

[target.'cfg(unix)'.dependencies.explicit]
optional = true
"#;

    #[test]
    fn all_features() {
        assert_eq!(
            features(MANIFEST, false),
            ["before", "explicit", "foo", "explicit", "after"]
        );
    }

    #[test]
    fn dependency_only_features() {
        assert_eq!(
            features(MANIFEST, true),
            ["before", "explicit", "after", "explicit"]
        );
    }

    #[test]
    fn resolves_feature_by_name() {
        let file = TomlPsiFactory::create_file(MANIFEST);
        assert_eq!(file.resolve_feature("explicit", false).len(), 2);
        assert_eq!(file.resolve_feature("missing", false).len(), 0);
    }
}
