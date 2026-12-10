//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/settings/RustfmtProjectSettingsService.kt

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::toolchain::RustChannel;

use super::rs_project_settings_service_base::rust_channel_serde;
use super::{RsProjectSettingsBase, RsProjectSettingsServiceBase};

const SERVICE_NAME: &str = "RustfmtProjectSettings";

pub type RustfmtProjectSettingsService = RsProjectSettingsServiceBase<RustfmtProjectSettings>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RustfmtProjectSettings {
    pub additional_arguments: String,
    #[serde(with = "rust_channel_serde")]
    pub channel: RustChannel,
    pub envs: BTreeMap<String, String>,
    /// Formats whole files with rustfmt when it is available; ranges of a file are always
    /// formatted by the built-in formatter.
    pub use_rustfmt: bool,
    pub run_rustfmt_on_save: bool,
}

impl Default for RustfmtProjectSettings {
    fn default() -> RustfmtProjectSettings {
        RustfmtProjectSettings {
            additional_arguments: String::new(),
            channel: RustChannel::Default,
            envs: BTreeMap::new(),
            use_rustfmt: true,
            run_rustfmt_on_save: false,
        }
    }
}

impl RsProjectSettingsBase for RustfmtProjectSettings {
    const STATE_NAME: &'static str = SERVICE_NAME;
}

impl RsProjectSettingsServiceBase<RustfmtProjectSettings> {
    pub fn additional_arguments(&self) -> String {
        self.with_state(|it| it.additional_arguments.clone())
    }

    pub fn channel(&self) -> RustChannel {
        self.with_state(|it| it.channel)
    }

    pub fn envs(&self) -> BTreeMap<String, String> {
        self.with_state(|it| it.envs.clone())
    }

    pub fn use_rustfmt(&self) -> bool {
        self.with_state(|it| it.use_rustfmt)
    }

    pub fn run_rustfmt_on_save(&self) -> bool {
        self.with_state(|it| it.run_rustfmt_on_save)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialization() {
        let default = serde_json::to_value(RustfmtProjectSettings::default()).unwrap();
        assert_eq!(
            default,
            serde_json::json!({
                "additionalArguments": "",
                "channel": "[default]",
                "envs": {},
                "useRustfmt": true,
                "runRustfmtOnSave": false,
            })
        );

        let settings = RustfmtProjectSettings {
            additional_arguments: "--edition 2021".to_owned(),
            channel: RustChannel::Nightly,
            envs: BTreeMap::from([("RUSTFMT_LOG".to_owned(), "debug".to_owned())]),
            use_rustfmt: false,
            run_rustfmt_on_save: true,
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains(r#""channel":"nightly""#));
        let parsed: RustfmtProjectSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, settings);

        let unknown_channel: RustfmtProjectSettings =
            serde_json::from_str(r#"{"channel": "unknown"}"#).unwrap();
        assert_eq!(unknown_channel.channel, RustChannel::Default);
        assert!(unknown_channel.use_rustfmt);
    }

    #[test]
    fn service_getters() {
        let service = RustfmtProjectSettingsService::default();
        assert!(service.use_rustfmt());
        service.modify(|it| {
            it.use_rustfmt = false;
            it.channel = RustChannel::Beta;
        });
        assert!(!service.use_rustfmt());
        assert!(!service.run_rustfmt_on_save());
        assert_eq!(service.channel(), RustChannel::Beta);
        assert_eq!(service.additional_arguments(), "");
        assert!(service.envs().is_empty());
    }
}
