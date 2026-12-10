//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/settings/RustProjectSettingsService.kt

use std::sync::Arc;

use camino::Utf8Path;
use serde::{Deserialize, Serialize};

use rover_base::openapiext::is_unit_test_mode;

use crate::project::workspace::FeatureActivation;
use crate::toolchain::{RsToolchainBase, get_toolchain, suggest};

use super::{RsProjectSettingsBase, RsProjectSettingsServiceBase};

const SERVICE_NAME: &str = "RustProjectSettings";

pub const DEFAULT_AUTO_UPDATE_DELAY_MS: u64 = 1000;

pub type RustProjectSettingsService = RsProjectSettingsServiceBase<RustProjectSettings>;

/// The toolchain of the project. In unit tests a toolchain is suggested if none is configured.
pub fn toolchain(rust_settings: &RustProjectSettingsService) -> Option<Arc<dyn RsToolchainBase>> {
    match rust_settings.toolchain() {
        Some(toolchain) => Some(toolchain),
        None if is_unit_test_mode() => suggest(),
        None => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MacroExpansionEngine {
    Disabled,
    /// Can't be selected by a user anymore, it exists for compatibility with saved settings.
    Old,
    #[default]
    New,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RustProjectSettings {
    /// Affects cargo metadata.
    pub toolchain_home_directory: Option<String>,
    pub auto_show_errors_in_editor: bool,
    pub auto_update_enabled: bool,
    /// How long `Cargo.toml` must stay unchanged before an automatic project refresh starts.
    pub auto_update_delay_ms: u64,
    /// Affects the feature state of workspace packages.
    pub feature_activation: FeatureActivation,
    /// Usually, we use `rustup` to find stdlib automatically, but if one does not use rustup,
    /// it's possible to provide path to stdlib explicitly. Affects cargo metadata.
    pub explicit_path_to_stdlib: Option<String>,
    /// Affects highlighting.
    pub compile_all_targets: bool,
    pub use_offline: bool,
    pub macro_expansion_engine: MacroExpansionEngine,
    /// Affects highlighting. Settings listeners must also drop the doctest injection caches
    /// when it changes.
    pub doctest_injection_enabled: bool,
}

impl Default for RustProjectSettings {
    fn default() -> RustProjectSettings {
        RustProjectSettings {
            toolchain_home_directory: None,
            auto_show_errors_in_editor: true,
            auto_update_enabled: true,
            auto_update_delay_ms: DEFAULT_AUTO_UPDATE_DELAY_MS,
            feature_activation: FeatureActivation::default(),
            explicit_path_to_stdlib: None,
            compile_all_targets: true,
            use_offline: false,
            macro_expansion_engine: MacroExpansionEngine::default(),
            doctest_injection_enabled: true,
        }
    }
}

impl RustProjectSettings {
    pub fn toolchain(&self) -> Option<Arc<dyn RsToolchainBase>> {
        let home = self.toolchain_home_directory.as_deref()?;
        get_toolchain(Utf8Path::new(home))
    }

    pub fn set_toolchain(&mut self, toolchain: Option<&dyn RsToolchainBase>) {
        self.toolchain_home_directory =
            toolchain.map(|it| it.location().as_str().replace('\\', "/"));
    }
}

impl RsProjectSettingsBase for RustProjectSettings {
    const STATE_NAME: &'static str = SERVICE_NAME;

    fn affects_cargo_metadata(old: &Self, new: &Self) -> bool {
        old.toolchain_home_directory != new.toolchain_home_directory
            || old.explicit_path_to_stdlib != new.explicit_path_to_stdlib
            || old.feature_activation != new.feature_activation
    }

    fn affects_highlighting(old: &Self, new: &Self) -> bool {
        old.compile_all_targets != new.compile_all_targets
            || old.doctest_injection_enabled != new.doctest_injection_enabled
    }

    fn after_load(&mut self) {
        if self.macro_expansion_engine == MacroExpansionEngine::Old {
            self.macro_expansion_engine = MacroExpansionEngine::New;
        }
    }
}

impl RsProjectSettingsServiceBase<RustProjectSettings> {
    pub fn toolchain(&self) -> Option<Arc<dyn RsToolchainBase>> {
        self.with_state(RustProjectSettings::toolchain)
    }

    pub fn explicit_path_to_stdlib(&self) -> Option<String> {
        self.with_state(|it| it.explicit_path_to_stdlib.clone())
    }

    pub fn auto_show_errors_in_editor(&self) -> bool {
        self.with_state(|it| it.auto_show_errors_in_editor)
    }

    pub fn auto_update_enabled(&self) -> bool {
        self.with_state(|it| it.auto_update_enabled)
    }

    pub fn auto_update_delay_ms(&self) -> u64 {
        self.with_state(|it| it.auto_update_delay_ms)
    }

    pub fn feature_activation(&self) -> FeatureActivation {
        self.with_state(|it| it.feature_activation)
    }

    pub fn compile_all_targets(&self) -> bool {
        self.with_state(|it| it.compile_all_targets)
    }

    pub fn use_offline(&self) -> bool {
        self.with_state(|it| it.use_offline)
    }

    pub fn macro_expansion_engine(&self) -> MacroExpansionEngine {
        self.with_state(|it| it.macro_expansion_engine)
    }

    pub fn doctest_injection_enabled(&self) -> bool {
        self.with_state(|it| it.doctest_injection_enabled)
    }
}

#[cfg(test)]
mod tests {
    use parking_lot::Mutex;

    use super::*;
    use crate::project::settings::{DynSettingsChangedEvent, SettingsChangedEventBase};
    use crate::toolchain::RsLocalToolchain;

    #[test]
    fn serialization() {
        let settings = RustProjectSettings {
            toolchain_home_directory: Some("/home/user/.cargo/bin".to_owned()),
            use_offline: true,
            ..RustProjectSettings::default()
        };
        let json = serde_json::to_value(&settings).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "toolchainHomeDirectory": "/home/user/.cargo/bin",
                "autoShowErrorsInEditor": true,
                "autoUpdateEnabled": true,
                "autoUpdateDelayMs": 1000,
                "featureActivation": "cargoDefault",
                "explicitPathToStdlib": null,
                "compileAllTargets": true,
                "useOffline": true,
                "macroExpansionEngine": "NEW",
                "doctestInjectionEnabled": true,
            })
        );
        let parsed: RustProjectSettings = serde_json::from_value(json).unwrap();
        assert_eq!(parsed, settings);

        let partial: RustProjectSettings = serde_json::from_str(
            r#"{"compileAllTargets": false, "macroExpansionEngine": "DISABLED"}"#,
        )
        .unwrap();
        assert!(!partial.compile_all_targets);
        assert!(partial.auto_update_enabled);
        assert_eq!(
            partial.macro_expansion_engine,
            MacroExpansionEngine::Disabled
        );
    }

    #[test]
    fn old_macro_expansion_engine_is_migrated() {
        let service = RustProjectSettingsService::default();
        let state: RustProjectSettings =
            serde_json::from_str(r#"{"macroExpansionEngine": "OLD"}"#).unwrap();
        assert_eq!(state.macro_expansion_engine, MacroExpansionEngine::Old);
        service.load_state(state);
        assert_eq!(service.macro_expansion_engine(), MacroExpansionEngine::New);
    }

    #[test]
    fn toolchain_property() {
        let mut settings = RustProjectSettings::default();
        let toolchain = RsLocalToolchain::new("/opt/rust/bin");
        settings.set_toolchain(Some(&toolchain));
        assert_eq!(
            settings.toolchain_home_directory.as_deref(),
            Some("/opt/rust/bin")
        );
        settings.set_toolchain(None);
        assert_eq!(settings.toolchain_home_directory, None);
        assert!(settings.toolchain().is_none());
    }

    #[test]
    fn changed_properties() {
        let service = RustProjectSettingsService::default();
        let events: Arc<Mutex<Vec<(bool, bool, bool)>>> = Arc::default();
        service.subscribe(Arc::new({
            let events = events.clone();
            move |event: &dyn DynSettingsChangedEvent| {
                let event: &SettingsChangedEventBase<RustProjectSettings> =
                    event.downcast_ref().unwrap();
                events.lock().push((
                    event.affects_cargo_metadata(),
                    event.affects_highlighting(),
                    event.is_changed(|it| &it.doctest_injection_enabled),
                ));
            }
        }));
        service.modify(|it| it.explicit_path_to_stdlib = Some("/stdlib".to_owned()));
        service.modify(|it| it.doctest_injection_enabled = false);
        service.modify(|it| it.use_offline = true);
        assert_eq!(
            *events.lock(),
            [
                (true, false, false),
                (false, true, true),
                (false, false, false)
            ]
        );
        assert!(service.use_offline());
        assert_eq!(
            service.explicit_path_to_stdlib().as_deref(),
            Some("/stdlib")
        );
    }
}
