//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/processors/Util.kt

use crate::formatter::settings::RsCodeStyleSettings;

pub fn should_run_punctuation_processor(settings: &RsCodeStyleSettings) -> bool {
    !settings.preserve_punctuation
}
