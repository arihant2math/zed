//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/proc/ProMacroExpanderVersion.kt

/// The version of the proc macro server protocol, as reported by the `ApiVersionCheck` request.
#[allow(clippy::enum_variant_names)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProMacroExpanderVersion {
    NoVersionCheckVersion,
    VersionCheckVersion,
    EncodeCloseSpanVersion,
}

impl ProMacroExpanderVersion {
    pub const ALL: [ProMacroExpanderVersion; 3] = [
        ProMacroExpanderVersion::NoVersionCheckVersion,
        ProMacroExpanderVersion::VersionCheckVersion,
        ProMacroExpanderVersion::EncodeCloseSpanVersion,
    ];

    pub fn from(i: i64) -> Option<ProMacroExpanderVersion> {
        usize::try_from(i)
            .ok()
            .and_then(|i| ProMacroExpanderVersion::ALL.get(i).copied())
    }
}
