//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/value/RsInlayValueHintsProvider.kt

use rover_base::bundle::RsBundle;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{CfgUtilsExt, RsPatRangeExt, RsRangeExprExt};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsPatRange, RsRangeExpr};
use rover_syntax::red::{SyntaxNode, SyntaxToken};

use crate::framework::hints::{InlayHint, InlayHintKind, InlayHintPresentation};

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
        self.collect_in_range(db, file, settings, None)
    }

    /// Collects the hints of the elements of `file` intersecting `range` (the whole file if
    /// `None`); empty while the database is in dumb mode.
    pub fn collect_in_range(
        &self,
        db: &RoverDb,
        file: &RsFile,
        settings: &Settings,
        range: Option<TextRange>,
    ) -> Vec<InlayHint> {
        let mut hints = Vec::new();
        if db.is_dumb_mode() {
            return hints;
        }
        let intersects =
            |node: &SyntaxNode| range.is_none_or(|range| node.text_range().intersects(range));
        let mut pending: Vec<SyntaxNode> = Some(file.psi_node().syntax(db))
            .into_iter()
            .filter(intersects)
            .collect();
        while let Some(node) = pending.pop() {
            let visit_children = match AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(
                node.clone(),
            ))) {
                Some(element) => self.collect_element(db, &element, settings, &mut hints),
                None => true,
            };
            if visit_children {
                let children: Vec<_> = node.children().filter(intersects).collect();
                pending.extend(children.into_iter().rev());
            }
        }
        hints
    }

    /// Visits one element. Returns whether its children should be visited as well.
    pub fn collect_element(
        &self,
        db: &RoverDb,
        element: &AnyRsElement,
        settings: &Settings,
        hints: &mut Vec<InlayHint>,
    ) -> bool {
        if db.is_dumb_mode() {
            return true;
        }
        if element.kind() == SyntaxKind::MACRO_CALL {
            return false;
        }
        if settings.show_for_expressions {
            self.present_expression(db, element, hints);
        }
        if settings.show_for_patterns {
            self.present_pattern(db, element, hints);
        }
        true
    }

    fn present_expression(&self, db: &RoverDb, expr: &AnyRsElement, hints: &mut Vec<InlayHint>) {
        let Some(expr) = expr.cast::<PsiNode<RsRangeExpr>>() else {
            return;
        };
        if !expr.is_enabled_by_cfg(db) {
            return;
        }
        let end = expr.end(db).map(|end| end.text_range().start());
        let Some(end) = self.get_presentation_infos(end, expr.op(db).as_ref()) else {
            return;
        };
        hints.push(inline_hint(end));
    }

    fn present_pattern(&self, db: &RoverDb, pat: &AnyRsElement, hints: &mut Vec<InlayHint>) {
        let Some(pat) = pat.cast::<PsiNode<RsPatRange>>() else {
            return;
        };
        if !pat.is_enabled_by_cfg(db) {
            return;
        }
        let end = pat.end(db).map(|end| end.text_range().start());
        let Some(end) = self.get_presentation_infos(end, pat.op(db).as_ref()) else {
            return;
        };
        hints.push(inline_hint(end));
    }

    fn get_presentation_infos(
        &self,
        offset_end: Option<TextSize>,
        range: Option<&SyntaxToken>,
    ) -> Option<PresentationInfo> {
        let text_end = match range?.kind() {
            kind if kind == SyntaxKind::DOTDOT.raw() => "<",
            _ => return None,
        };
        Some(PresentationInfo {
            presentation: InlayHintPresentation::text(text_end),
            offset: offset_end?,
        })
    }
}

/// The inset of the disabling menu is the `padding_left` of the hint.
fn inline_hint(info: PresentationInfo) -> InlayHint {
    InlayHint {
        offset: info.offset,
        kind: InlayHintKind::Other,
        presentation: info.presentation,
        padding_left: true,
        padding_right: false,
        relates_to_preceding_text: false,
    }
}
