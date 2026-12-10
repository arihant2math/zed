//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/proc/ProMacroExpanderVersion.kt

use super::request::SpanMode;

/// The version of the proc macro server protocol, as reported by the `ApiVersionCheck` request.
#[allow(clippy::enum_variant_names)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProMacroExpanderVersion {
    NoVersionCheckVersion,
    VersionCheckVersion,
    EncodeCloseSpanVersion,
    /// The `ExpandMacro` request carries the token ids of the def, call and mixed site spans.
    HasGlobalSpans,
    /// The server accepts `SetConfig` and can work with rust-analyzer spans: the trees carry
    /// indices into a span data table sent along with them.
    RustAnalyzerSpanSupport,
    /// Literals carry their kind and suffix, identifiers their rawness.
    ExtendedLeafData,
    /// AST ids of rust-analyzer spans are hashed. Rover only uses the root AST id, which is the
    /// same in every encoding.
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

    /// The newest supported version. Servers reporting a newer one are not used, since they
    /// decode requests according to their own version.
    pub const LATEST: ProMacroExpanderVersion = ProMacroExpanderVersion::HashedAstId;

    pub fn from(i: i64) -> Option<ProMacroExpanderVersion> {
        usize::try_from(i)
            .ok()
            .and_then(|i| ProMacroExpanderVersion::ALL.get(i).copied())
    }

    /// The version number reported by the `ApiVersionCheck` request.
    pub fn number(self) -> u32 {
        self as u32
    }

    /// The span mode requests are sent in: the rust-analyzer span mode whenever the server
    /// supports it.
    pub fn span_mode(self) -> SpanMode {
        if self >= ProMacroExpanderVersion::RustAnalyzerSpanSupport {
            SpanMode::RustAnalyzer
        } else {
            SpanMode::Id
        }
    }
}
