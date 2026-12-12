//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/Util.kt

use rover_base::openapiext::Testmark;
use rover_syntax::generated::SyntaxKind::*;
use rover_syntax::red::SyntaxNode;

use crate::framework::CommonCodeStyleSettings;

use super::settings::RsCodeStyleSettings;

/// The code style settings of a project: the language-independent ones for Rust and the
/// Rust-specific ones.
#[derive(Debug, Clone, Default)]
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

/// Whether `node` has a `#[rustfmt::skip]` attribute (also `#![rustfmt::skip]`, the legacy
/// `#[rustfmt_skip]` and either inside `cfg_attr`), with which rustfmt keeps its text as
/// written.
pub fn has_rustfmt_skip_attr(node: &SyntaxNode) -> bool {
    node.children()
        .filter(|it| it.kind() == OUTER_ATTR.raw() || it.kind() == INNER_ATTR.raw())
        .filter_map(|attr| attr.children().find(|it| it.kind() == META_ITEM.raw()))
        .any(|meta_item| is_rustfmt_skip(&meta_item))
}

/// Whether `node` or one of its ancestors has a `#[rustfmt::skip]` attribute.
pub fn is_rustfmt_skipped(node: &SyntaxNode) -> bool {
    node.ancestors().any(|it| has_rustfmt_skip_attr(&it))
}

fn is_rustfmt_skip(meta_item: &SyntaxNode) -> bool {
    let Some(path) = meta_item.children().find(|it| it.kind() == PATH.raw()) else {
        return false;
    };
    let path: String = path.text().split_whitespace().collect();
    let args = meta_item
        .children()
        .find(|it| it.kind() == META_ITEM_ARGS.raw());
    match (path.as_str(), args) {
        ("rustfmt::skip" | "rustfmt_skip", None) => meta_item
            .children_with_tokens()
            .all(|it| it.kind() != EQ.raw()),
        ("cfg_attr", Some(args)) => args
            .children()
            .filter(|it| it.kind() == META_ITEM.raw())
            .skip(1)
            .any(|it| is_rustfmt_skip(&it)),
        _ => false,
    }
}
