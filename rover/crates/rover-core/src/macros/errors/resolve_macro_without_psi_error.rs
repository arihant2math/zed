//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/errors/ResolveMacroWithoutPsiError.kt

use crate::psi::rs_proc_macro_kind::RsProcMacroKind;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ResolveMacroWithoutPsiError {
    Unresolved,
    NoProcMacroArtifact,
    UnmatchedProcMacroKind {
        call_kind: RsProcMacroKind,
        def_kind: RsProcMacroKind,
    },
    /// See `RS_HARDCODED_PROC_MACRO_ATTRIBUTES`.
    HardcodedProcMacroAttribute,
}
