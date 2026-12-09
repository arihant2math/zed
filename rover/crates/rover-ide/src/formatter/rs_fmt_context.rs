//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/RsFmtContext.kt

use std::sync::Arc;

use crate::framework::{Alignment, CommonCodeStyleSettings, SpacingBuilder};

use super::impl_::create_spacing_builder;
use super::settings::RsCodeStyleSettings;
use super::util::{CodeStyleSettings, CodeStyleSettingsExt};

#[derive(Debug, Clone)]
pub struct RsFmtContext {
    pub common_settings: CommonCodeStyleSettings,
    pub rust_settings: RsCodeStyleSettings,
    pub spacing_builder: Arc<SpacingBuilder>,

    /// Stores shared alignment object, e.g. for function declarations's parameters, return type
    /// & where clause.
    pub shared_alignment: Option<Alignment>,

    /// Determine whether we have spotted opening delimiter during construction of a _flat
    /// block_'s sub blocks list.
    ///
    /// We only care about opening delimiters (`(`, `[`, `{`, `<`, `|`) here, because none of flat
    /// blocks has any children after block part (apart from closing delimiter, which we have to
    /// handle separately anyways).
    ///
    /// See [`is_flat_block`](super::impl_::is_flat_block).
    pub met_lbrace: bool,
}

impl RsFmtContext {
    pub fn new(
        common_settings: CommonCodeStyleSettings,
        rust_settings: RsCodeStyleSettings,
        spacing_builder: Arc<SpacingBuilder>,
        shared_alignment: Option<Alignment>,
        met_lbrace: bool,
    ) -> RsFmtContext {
        RsFmtContext {
            common_settings,
            rust_settings,
            spacing_builder,
            shared_alignment,
            met_lbrace,
        }
    }

    pub fn create(settings: &CodeStyleSettings) -> RsFmtContext {
        let common_settings = settings.common_settings().clone();
        let rust_settings = settings.rust().clone();
        let spacing_builder = create_spacing_builder(&common_settings, &rust_settings);
        RsFmtContext::new(
            common_settings,
            rust_settings,
            Arc::new(spacing_builder),
            None,
            false,
        )
    }
}
