//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/settings/RustAdvancedSettings.kt

use std::sync::LazyLock;

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

pub const MACROS_MAXIMUM_RECURSION_LIMIT_SETTING_KEY: &str =
    "org.rust.macros.maximum.recursion.limit";

/// Application-wide advanced settings of the plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RustAdvancedSettings {
    #[serde(rename = "org.rust.macros.maximum.recursion.limit")]
    pub macros_maximum_recursion_limit: i32,
}

impl Default for RustAdvancedSettings {
    fn default() -> RustAdvancedSettings {
        RustAdvancedSettings {
            macros_maximum_recursion_limit: 1000,
        }
    }
}

static ADVANCED_SETTINGS: LazyLock<RwLock<RustAdvancedSettings>> =
    LazyLock::new(|| RwLock::new(RustAdvancedSettings::default()));

impl RustAdvancedSettings {
    pub fn get() -> RustAdvancedSettings {
        ADVANCED_SETTINGS.read().clone()
    }

    pub fn set(settings: RustAdvancedSettings) {
        *ADVANCED_SETTINGS.write() = settings;
    }
}

/// The maximum macro recursion limit; non-positive values mean no limit.
pub fn get_maximum_recursion_limit() -> i32 {
    recursion_limit(ADVANCED_SETTINGS.read().macros_maximum_recursion_limit)
}

fn recursion_limit(value: i32) -> i32 {
    if value <= 0 { i32::MAX } else { value }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialization() {
        let settings: RustAdvancedSettings =
            serde_json::from_str(r#"{"org.rust.macros.maximum.recursion.limit": 64}"#).unwrap();
        assert_eq!(settings.macros_maximum_recursion_limit, 64);
        assert_eq!(
            serde_json::to_value(RustAdvancedSettings::default()).unwrap(),
            serde_json::json!({ MACROS_MAXIMUM_RECURSION_LIMIT_SETTING_KEY: 1000 })
        );
        let empty: RustAdvancedSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, RustAdvancedSettings::default());
    }

    #[test]
    fn maximum_recursion_limit() {
        assert_eq!(get_maximum_recursion_limit(), 1000);
        assert_eq!(RustAdvancedSettings::get(), RustAdvancedSettings::default());
        assert_eq!(recursion_limit(128), 128);
        assert_eq!(recursion_limit(0), i32::MAX);
        assert_eq!(recursion_limit(-1), i32::MAX);
    }
}
