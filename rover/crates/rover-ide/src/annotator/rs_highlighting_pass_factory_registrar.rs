//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsHighlightingPassFactoryRegistrar.kt

use crate::annotator::rs_external_linter_pass::RsExternalLinterPassFactory;
use crate::annotator::rs_macro_expansion_highlighting_pass::RsMacroExpansionHighlightingPassFactory;

/// Registers the highlighting passes of Rust files that run in addition to the annotators.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsHighlightingPassFactoryRegistrar;

impl RsHighlightingPassFactoryRegistrar {
    pub fn register_highlighting_pass_factory() -> (
        RsExternalLinterPassFactory,
        RsMacroExpansionHighlightingPassFactory,
    ) {
        (
            RsExternalLinterPassFactory,
            RsMacroExpansionHighlightingPassFactory::default(),
        )
    }
}
