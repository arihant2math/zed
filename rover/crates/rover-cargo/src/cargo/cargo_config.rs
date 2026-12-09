//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/CargoConfig.kt

use rustc_hash::FxHashMap;
use serde::Deserialize;

/// <https://doc.rust-lang.org/cargo/reference/config.html>
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CargoConfig {
    pub build_targets: Vec<String>,
    pub env: FxHashMap<String, EnvValue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct EnvValue {
    pub value: String,
    #[serde(rename = "force", default)]
    pub is_forced: bool,
    #[serde(rename = "relative", default)]
    pub is_relative: bool,
}

impl EnvValue {
    pub fn new(value: impl Into<String>) -> EnvValue {
        EnvValue {
            value: value.into(),
            is_forced: false,
            is_relative: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_value_defaults() {
        let value: EnvValue = serde_json::from_str(r#"{"value": "foo", "unknown": 1}"#).unwrap();
        assert_eq!(value, EnvValue::new("foo"));

        let value: EnvValue =
            serde_json::from_str(r#"{"value": "bar", "force": true, "relative": true}"#).unwrap();
        assert!(value.is_forced && value.is_relative);
    }
}
