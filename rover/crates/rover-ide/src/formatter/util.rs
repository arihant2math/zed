//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/Util.kt

use rover_base::openapiext::Testmark;

use crate::framework::CommonCodeStyleSettings;

use super::settings::RsCodeStyleSettings;

/// The code style settings of a project: the language-independent ones for Rust and the
/// Rust-specific ones.
#[derive(Debug, Clone)]
pub struct CodeStyleSettings {
    common_settings: CommonCodeStyleSettings,
    rust: RsCodeStyleSettings,
}

impl CodeStyleSettings {
    pub fn new(common_settings: CommonCodeStyleSettings, rust: RsCodeStyleSettings) -> Self {
        CodeStyleSettings {
            common_settings,
            rust,
        }
    }

    pub fn common_settings(&self) -> &CommonCodeStyleSettings {
        &self.common_settings
    }
}

pub trait CodeStyleSettingsExt {
    fn rust(&self) -> &RsCodeStyleSettings;
}

impl CodeStyleSettingsExt for CodeStyleSettings {
    fn rust(&self) -> &RsCodeStyleSettings {
        &self.rust
    }
}

pub struct RustfmtTestmarks;

impl RustfmtTestmarks {
    pub const RUSTFMT_USED: Testmark = Testmark::new("RustfmtTestmarks.RustfmtUsed");
}
