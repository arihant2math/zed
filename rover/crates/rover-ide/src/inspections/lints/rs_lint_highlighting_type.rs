//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsLintHighlightingType.kt

use crate::framework::annotator::ProblemHighlightType;

/// How a lint problem is highlighted at each lint level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RsLintHighlightingType {
    pub allow: ProblemHighlightType,
    pub warn: ProblemHighlightType,
    pub deny: ProblemHighlightType,
    pub forbid: ProblemHighlightType,
}

impl RsLintHighlightingType {
    pub const DEFAULT: RsLintHighlightingType =
        RsLintHighlightingType::with_warn(ProblemHighlightType::Warning);
    pub const WEAK_WARNING: RsLintHighlightingType =
        RsLintHighlightingType::with_warn(ProblemHighlightType::WeakWarning);
    pub const UNUSED_SYMBOL: RsLintHighlightingType =
        RsLintHighlightingType::with_warn(ProblemHighlightType::LikeUnusedSymbol);
    pub const DEPRECATED: RsLintHighlightingType =
        RsLintHighlightingType::with_warn(ProblemHighlightType::LikeDeprecated);

    const fn with_warn(warn: ProblemHighlightType) -> RsLintHighlightingType {
        RsLintHighlightingType {
            allow: ProblemHighlightType::Information,
            warn,
            deny: ProblemHighlightType::GenericError,
            forbid: ProblemHighlightType::GenericError,
        }
    }
}

impl Default for RsLintHighlightingType {
    fn default() -> RsLintHighlightingType {
        RsLintHighlightingType::DEFAULT
    }
}
