//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/value/RsInlayValueHintsProvider.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextSize;
use rover_core::psi::element::AnyRsElement;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::framework::hints::{InlayHint, InlayHintPresentation};

const KEY: &str = "rust.value.range.exclusive.hints";

/// Shows `<` before the end of exclusive range expressions and patterns.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsInlayValueHintsProvider;

/// A checkbox of the settings of a hints provider, IntelliJ's `ImmediateConfigurable.Case`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InlayHintsCase {
    pub name: String,
    pub id: &'static str,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Settings {
    pub show_for_expressions: bool,
    pub show_for_patterns: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            show_for_expressions: true,
            show_for_patterns: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresentationInfo {
    pub presentation: InlayHintPresentation,
    pub offset: TextSize,
}

impl RsInlayValueHintsProvider {
    pub fn key(&self) -> &'static str {
        KEY
    }

    pub fn name(&self) -> String {
        RsBundle::message("settings.rust.inlay.hints.title.values", &[])
    }

    pub fn preview_text(&self) -> Option<&'static str> {
        None
    }

    pub fn main_checkbox_text(&self) -> String {
        RsBundle::message("settings.rust.inlay.hints.for", &[])
    }

    pub fn cases(&self, settings: &Settings) -> Vec<InlayHintsCase> {
        vec![
            InlayHintsCase {
                name: RsBundle::message(
                    "settings.rust.inlay.hints.for.exclusive.range.expressions",
                    &[],
                ),
                id: "exclusive_range_expressions",
                enabled: settings.show_for_expressions,
            },
            InlayHintsCase {
                name: RsBundle::message(
                    "settings.rust.inlay.hints.for.exclusive.range.patterns",
                    &[],
                ),
                id: "exclusive_range_patterns",
                enabled: settings.show_for_patterns,
            },
        ]
    }

    pub fn create_settings(&self) -> Settings {
        Settings::default()
    }

    /// Collects the hints of `file`; empty while the database is in dumb mode.
    pub fn collect(&self, db: &RoverDb, file: &RsFile, settings: &Settings) -> Vec<InlayHint> {
        todo!()
    }

    /// Visits one element. Returns whether its children should be visited as well.
    pub fn collect_element(
        &self,
        db: &RoverDb,
        element: &AnyRsElement,
        settings: &Settings,
        hints: &mut Vec<InlayHint>,
    ) -> bool {
        todo!()
    }

    fn present_expression(&self, db: &RoverDb, expr: &AnyRsElement, hints: &mut Vec<InlayHint>) {
        todo!()
    }

    fn present_pattern(&self, db: &RoverDb, pat: &AnyRsElement, hints: &mut Vec<InlayHint>) {
        todo!()
    }

    fn get_presentation_infos(
        &self,
        offset_end: Option<TextSize>,
        range: Option<&SyntaxToken>,
    ) -> Option<PresentationInfo> {
        todo!()
    }
}
