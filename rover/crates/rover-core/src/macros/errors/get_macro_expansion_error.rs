//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/errors/GetMacroExpansionError.kt

use std::fmt;

use rover_base::bundle::RsBundle;
use rover_base::openapiext::rs_path_manager::RsPathManager;
use rover_syntax::parser::MacroExpansionContext;

use super::macro_expansion_error::{
    DeclMacroExpansionError, MacroExpansionError, ProcMacroExpansionError,
};
use super::resolve_macro_without_psi_error::ResolveMacroWithoutPsiError;
use crate::psi::rs_proc_macro_kind::RsProcMacroKind;

/// An error type for `RsPossibleMacroCall::expansion_result`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum GetMacroExpansionError {
    MacroExpansionIsDisabled,
    MacroExpansionEngineIsNotReady,
    IncludingFileNotFound,
    FileIncludedIntoMultiplePlaces,
    OldEngineStd,

    MemExpAttrMacro,
    MemExpParsingError {
        expansion_text: String,
        context: MacroExpansionContext,
    },

    ModDataNotFound,
    InconsistentExpansionExpandedFrom,
    TooDeepExpansion,
    NoMacroIndex,
    ExpansionNameNotFound,
    ExpansionFileNotFound,
    InconsistentExpansionCacheAndVfs,
    VirtualFileFoundButPsiIsNull,
    VirtualFileFoundButPsiIsUnknown,
    TooLargeExpansion,

    CfgDisabled,
    Skipped,
    Unresolved,
    NoProcMacroArtifact,
    UnmatchedProcMacroKind {
        call_kind: RsProcMacroKind,
        def_kind: RsProcMacroKind,
    },
    MacroCallSyntax,
    MacroDefSyntax,
    ExpansionError(MacroExpansionError),
}

impl GetMacroExpansionError {
    pub fn to_user_viewable_message(&self) -> String {
        use GetMacroExpansionError::*;
        match self {
            MacroExpansionIsDisabled => message("MacroExpansionIsDisabled"),
            MacroExpansionEngineIsNotReady => message("MacroExpansionEngineIsNotReady"),
            IncludingFileNotFound => message("IncludingFileNotFound"),
            FileIncludedIntoMultiplePlaces => message("FileIncludedIntoMultiplePlaces"),
            OldEngineStd => message("OldEngineStd"),
            MemExpAttrMacro => message("MemExpAttrMacro"),
            MemExpParsingError {
                expansion_text,
                context,
            } => RsBundle::message(
                "macro.expansion.error.MemExpParsingError.message",
                &[expansion_text, &kotlin_enum_name(context)],
            ),
            CfgDisabled => message("CfgDisabled"),
            MacroCallSyntax => message("MacroCallSyntax"),
            MacroDefSyntax => message("MacroDefSyntax"),
            Skipped => message("Skipped"),
            Unresolved => message("Unresolved"),
            NoProcMacroArtifact => message("NoProcMacroArtifact"),
            UnmatchedProcMacroKind {
                call_kind,
                def_kind,
            } => RsBundle::message(
                "macro.expansion.error.UnmatchedProcMacroKind.message",
                &[&kotlin_enum_name(def_kind), &kotlin_enum_name(call_kind)],
            ),
            ExpansionError(error) => expansion_error_message(error),
            ModDataNotFound => message("ModDataNotFound"),
            InconsistentExpansionExpandedFrom => message("InconsistentExpansionExpandedFrom"),
            TooDeepExpansion => message("TooDeepExpansion"),
            NoMacroIndex => message("NoMacroIndex"),
            ExpansionNameNotFound => message("ExpansionNameNotFound"),
            ExpansionFileNotFound => message("ExpansionFileNotFound"),
            InconsistentExpansionCacheAndVfs => message("InconsistentExpansionCacheAndVfs"),
            VirtualFileFoundButPsiIsNull => message("VirtualFileFoundButPsiIsNull"),
            VirtualFileFoundButPsiIsUnknown => message("VirtualFileFoundButPsiIsUnknown"),
            TooLargeExpansion => message("TooLargeExpansion"),
        }
    }

    fn variant_name(&self) -> &'static str {
        use GetMacroExpansionError::*;
        match self {
            MacroExpansionIsDisabled => "MacroExpansionIsDisabled",
            MacroExpansionEngineIsNotReady => "MacroExpansionEngineIsNotReady",
            IncludingFileNotFound => "IncludingFileNotFound",
            FileIncludedIntoMultiplePlaces => "FileIncludedIntoMultiplePlaces",
            OldEngineStd => "OldEngineStd",
            MemExpAttrMacro => "MemExpAttrMacro",
            MemExpParsingError { .. } => "MemExpParsingError",
            ModDataNotFound => "ModDataNotFound",
            InconsistentExpansionExpandedFrom => "InconsistentExpansionExpandedFrom",
            TooDeepExpansion => "TooDeepExpansion",
            NoMacroIndex => "NoMacroIndex",
            ExpansionNameNotFound => "ExpansionNameNotFound",
            ExpansionFileNotFound => "ExpansionFileNotFound",
            InconsistentExpansionCacheAndVfs => "InconsistentExpansionCacheAndVfs",
            VirtualFileFoundButPsiIsNull => "VirtualFileFoundButPsiIsNull",
            VirtualFileFoundButPsiIsUnknown => "VirtualFileFoundButPsiIsUnknown",
            TooLargeExpansion => "TooLargeExpansion",
            CfgDisabled => "CfgDisabled",
            Skipped => "Skipped",
            Unresolved => "Unresolved",
            NoProcMacroArtifact => "NoProcMacroArtifact",
            UnmatchedProcMacroKind { .. } => "UnmatchedProcMacroKind",
            MacroCallSyntax => "MacroCallSyntax",
            MacroDefSyntax => "MacroDefSyntax",
            ExpansionError(_) => "ExpansionError",
        }
    }
}

impl fmt::Display for GetMacroExpansionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GetMacroExpansionError.{}", self.variant_name())
    }
}

impl From<MacroExpansionError> for GetMacroExpansionError {
    fn from(error: MacroExpansionError) -> Self {
        GetMacroExpansionError::ExpansionError(error)
    }
}

pub trait GetMacroExpansionErrorExt {
    fn to_expansion_error(&self) -> GetMacroExpansionError;
}

impl GetMacroExpansionErrorExt for ResolveMacroWithoutPsiError {
    fn to_expansion_error(&self) -> GetMacroExpansionError {
        match self {
            ResolveMacroWithoutPsiError::Unresolved => GetMacroExpansionError::Unresolved,
            ResolveMacroWithoutPsiError::NoProcMacroArtifact => {
                GetMacroExpansionError::NoProcMacroArtifact
            }
            ResolveMacroWithoutPsiError::UnmatchedProcMacroKind {
                call_kind,
                def_kind,
            } => GetMacroExpansionError::UnmatchedProcMacroKind {
                call_kind: *call_kind,
                def_kind: *def_kind,
            },
            ResolveMacroWithoutPsiError::HardcodedProcMacroAttribute => {
                GetMacroExpansionError::Skipped
            }
        }
    }
}

fn message(name: &str) -> String {
    RsBundle::message(&format!("macro.expansion.error.{name}.message"), &[])
}

fn expansion_error_message(error: &MacroExpansionError) -> String {
    match error {
        MacroExpansionError::Builtin => message("BuiltinMacroExpansionError"),
        MacroExpansionError::Decl(error) => match error {
            DeclMacroExpansionError::DefSyntax => message("DeclMacroExpansionError.DefSyntax"),
            DeclMacroExpansionError::TooLargeExpansion => {
                message("DeclMacroExpansionError.TooLargeExpansion")
            }
            DeclMacroExpansionError::Matching(_) => message("DeclMacroExpansionError.Matching"),
        },
        MacroExpansionError::Proc(error) => match error {
            ProcMacroExpansionError::ServerSideError(text) => RsBundle::message(
                "macro.expansion.error.ProcMacroExpansionError.ServerSideError.message",
                &[text],
            ),
            ProcMacroExpansionError::Timeout(timeout) => RsBundle::message(
                "macro.expansion.error.ProcMacroExpansionError.Timeout.message",
                &[timeout],
            ),
            ProcMacroExpansionError::UnsupportedExpanderVersion(version) => RsBundle::message(
                "macro.expansion.error.ProcMacroExpansionError.UnsupportedExpanderVersion.message",
                &[version],
            ),
            ProcMacroExpansionError::ProcessAborted(exit_code) => RsBundle::message(
                "macro.expansion.error.ProcMacroExpansionError.ProcessAborted.message",
                &[exit_code],
            ),
            ProcMacroExpansionError::IoExceptionThrown => {
                message("ProcMacroExpansionError.IOExceptionThrown")
            }
            ProcMacroExpansionError::CantRunExpander => RsBundle::message(
                "macro.expansion.error.ProcMacroExpansionError.CantRunExpander.message",
                &[&RsPathManager::INTELLIJ_RUST_NATIVE_HELPER],
            ),
            ProcMacroExpansionError::ExecutableNotFound => RsBundle::message(
                "macro.expansion.error.ProcMacroExpansionError.ExecutableNotFound.message",
                &[&RsPathManager::INTELLIJ_RUST_NATIVE_HELPER],
            ),
            ProcMacroExpansionError::ProcMacroExpansionIsDisabled => {
                message("ProcMacroExpansionError.ProcMacroExpansionIsDisabled")
            }
        },
    }
}

/// The name of an enum value as `Enum.name` gives it in Kotlin: `FunctionLike` -> `FUNCTION_LIKE`.
fn kotlin_enum_name(value: &impl fmt::Debug) -> String {
    let name = format!("{value:?}");
    let mut result = String::with_capacity(name.len() + 2);
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() && i != 0 {
            result.push('_');
        }
        result.push(c.to_ascii_uppercase());
    }
    result
}
