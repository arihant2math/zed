//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/folding/impl/RsCodeFoldingSettingsImpl.kt

use serde::{Deserialize, Serialize};

use crate::folding::RsCodeFoldingSettings;

/// Persisted under the name `RsCodeFoldingSettings` in `editor.codeinsight.xml`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RsCodeFoldingSettingsImpl {
    pub collapsible_one_line_methods: bool,
}

impl RsCodeFoldingSettingsImpl {
    pub const STATE_NAME: &'static str = "RsCodeFoldingSettings";

    pub fn state(&self) -> &RsCodeFoldingSettingsImpl {
        self
    }

    pub fn load_state(&mut self, state: &RsCodeFoldingSettingsImpl) {
        self.clone_from(state);
    }
}

impl Default for RsCodeFoldingSettingsImpl {
    fn default() -> Self {
        Self {
            collapsible_one_line_methods: true,
        }
    }
}

impl RsCodeFoldingSettings for RsCodeFoldingSettingsImpl {
    fn collapsible_one_line_methods(&self) -> bool {
        self.collapsible_one_line_methods
    }

    fn set_collapsible_one_line_methods(&mut self, value: bool) {
        self.collapsible_one_line_methods = value;
    }
}
