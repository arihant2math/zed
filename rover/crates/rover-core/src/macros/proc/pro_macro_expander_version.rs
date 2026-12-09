//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/proc/ProMacroExpanderVersion.kt

/// The version of the proc macro server protocol, as reported by the `ApiVersionCheck` request.
#[allow(clippy::enum_variant_names)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProMacroExpanderVersion {
    NoVersionCheckVersion,
    VersionCheckVersion,
    EncodeCloseSpanVersion,
    /// The `ExpandMacro` request carries the token ids of the def, call and mixed site spans.
    HasGlobalSpans,
    /// The server accepts `SetConfig` and can work with rust-analyzer spans. Rover keeps using
    /// the default token id mode.
    RustAnalyzerSpanSupport,
    /// Literals carry their kind and suffix, identifiers their rawness.
    ExtendedLeafData,
    /// Only changes the rust-analyzer span mode.
    HashedAstId,
}

impl ProMacroExpanderVersion {
    pub const ALL: [ProMacroExpanderVersion; 7] = [
        ProMacroExpanderVersion::NoVersionCheckVersion,
        ProMacroExpanderVersion::VersionCheckVersion,
        ProMacroExpanderVersion::EncodeCloseSpanVersion,
        ProMacroExpanderVersion::HasGlobalSpans,
        ProMacroExpanderVersion::RustAnalyzerSpanSupport,
        ProMacroExpanderVersion::ExtendedLeafData,
        ProMacroExpanderVersion::HashedAstId,
    ];

    pub fn from(i: i64) -> Option<ProMacroExpanderVersion> {
        usize::try_from(i)
            .ok()
            .and_then(|i| ProMacroExpanderVersion::ALL.get(i).copied())
    }
}
