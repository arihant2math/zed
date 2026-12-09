//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/settings/RsExternalLinterProjectSettingsService.kt

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::toolchain::{ExternalLinter, RustChannel};

use super::rs_project_settings_service_base::{external_linter_serde, rust_channel_serde};
use super::{RsProjectSettingsBase, RsProjectSettingsServiceBase};

const SERVICE_NAME: &str = "RsExternalLinterProjectSettings";

pub type RsExternalLinterProjectSettingsService =
    RsProjectSettingsServiceBase<RsExternalLinterProjectSettings>;

/// All properties affect highlighting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RsExternalLinterProjectSettings {
    #[serde(with = "external_linter_serde")]
    pub tool: ExternalLinter,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub additional_arguments: String,
    #[serde(with = "rust_channel_serde")]
    pub channel: RustChannel,
    pub envs: BTreeMap<String, String>,
    pub run_on_the_fly: bool,
}

impl Default for RsExternalLinterProjectSettings {
    fn default() -> RsExternalLinterProjectSettings {
        RsExternalLinterProjectSettings {
            tool: ExternalLinter::DEFAULT,
            additional_arguments: String::new(),
            channel: RustChannel::Default,
            envs: BTreeMap::new(),
            run_on_the_fly: false,
        }
    }
}

impl RsProjectSettingsBase for RsExternalLinterProjectSettings {
    const STATE_NAME: &'static str = SERVICE_NAME;

    fn affects_highlighting(old: &Self, new: &Self) -> bool {
        old != new
    }
}

impl RsProjectSettingsServiceBase<RsExternalLinterProjectSettings> {
    pub fn tool(&self) -> ExternalLinter {
        self.with_state(|it| it.tool)
    }

    pub fn additional_arguments(&self) -> String {
        self.with_state(|it| it.additional_arguments.clone())
    }

    pub fn channel(&self) -> RustChannel {
        self.with_state(|it| it.channel)
    }

    pub fn envs(&self) -> BTreeMap<String, String> {
        self.with_state(|it| it.envs.clone())
    }

    pub fn run_on_the_fly(&self) -> bool {
        self.with_state(|it| it.run_on_the_fly)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::project::settings::DynSettingsChangedEvent;

    #[test]
    fn serialization() {
        let settings = RsExternalLinterProjectSettings {
            tool: ExternalLinter::Clippy,
            additional_arguments: "-- -W clippy::pedantic".to_owned(),
            channel: RustChannel::Stable,
            envs: BTreeMap::new(),
            run_on_the_fly: true,
        };
        let json = serde_json::to_value(&settings).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "tool": "CLIPPY",
                "additionalArguments": "-- -W clippy::pedantic",
                "channel": "STABLE",
                "envs": {},
                "runOnTheFly": true,
            })
        );
        let parsed: RsExternalLinterProjectSettings = serde_json::from_value(json).unwrap();
        assert_eq!(parsed, settings);

        let empty: RsExternalLinterProjectSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, RsExternalLinterProjectSettings::default());
        assert_eq!(empty.tool, ExternalLinter::CargoCheck);
    }

    #[test]
    fn every_property_affects_highlighting() {
        let service = RsExternalLinterProjectSettingsService::default();
        let highlighting_changes = Arc::new(AtomicUsize::new(0));
        service.subscribe(Arc::new({
            let highlighting_changes = highlighting_changes.clone();
            move |event: &dyn DynSettingsChangedEvent| {
                assert!(!event.affects_cargo_metadata());
                if event.affects_highlighting() {
                    highlighting_changes.fetch_add(1, Ordering::Relaxed);
                }
            }
        }));
        service.modify(|it| it.tool = ExternalLinter::Clippy);
        service.modify(|it| it.run_on_the_fly = true);
        service.modify(|it| {
            it.envs.insert("A".to_owned(), "B".to_owned());
        });
        service.modify(|_| {});
        assert_eq!(highlighting_changes.load(Ordering::Relaxed), 3);
        assert_eq!(service.tool(), ExternalLinter::Clippy);
        assert!(service.run_on_the_fly());
        assert_eq!(service.envs().len(), 1);
    }
}
