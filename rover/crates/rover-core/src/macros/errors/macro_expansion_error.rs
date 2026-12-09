//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/errors/MacroExpansionError.kt

use std::fmt;
use std::io::{self, Read, Write};

use rover_base::stdext::{IoDataInputExt, IoDataOutputExt};

use crate::macros::decl::fragment_kind::FragmentKind;

/// An error type for `MacroExpander`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MacroExpansionError {
    Decl(DeclMacroExpansionError),
    Proc(ProcMacroExpansionError),
    Builtin,
}

impl MacroExpansionError {
    /// Some proc macro errors are not cached because they are pretty unstable
    /// (subsequent macro invocations may succeed).
    pub fn can_cache_error(&self) -> bool {
        match self {
            MacroExpansionError::Decl(_) | MacroExpansionError::Builtin => true,
            MacroExpansionError::Proc(_) => false,
        }
    }
}

impl fmt::Display for MacroExpansionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MacroExpansionError::Decl(error) => error.fmt(f),
            MacroExpansionError::Proc(error) => error.fmt(f),
            MacroExpansionError::Builtin => f.write_str("BuiltinMacroExpansionError"),
        }
    }
}

impl From<DeclMacroExpansionError> for MacroExpansionError {
    fn from(error: DeclMacroExpansionError) -> Self {
        MacroExpansionError::Decl(error)
    }
}

impl From<ProcMacroExpansionError> for MacroExpansionError {
    fn from(error: ProcMacroExpansionError) -> Self {
        MacroExpansionError::Proc(error)
    }
}

impl From<BuiltinMacroExpansionError> for MacroExpansionError {
    fn from(_: BuiltinMacroExpansionError) -> Self {
        MacroExpansionError::Builtin
    }
}

/// The `MacroExpansionError::Builtin` error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BuiltinMacroExpansionError;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DeclMacroExpansionError {
    Matching(Vec<MacroMatchingError>),
    DefSyntax,
    TooLargeExpansion,
}

impl fmt::Display for DeclMacroExpansionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeclMacroExpansionError::Matching(errors) => {
                f.write_str("Matching(errors=[")?;
                for (i, error) in errors.iter().enumerate() {
                    if i != 0 {
                        f.write_str(", ")?;
                    }
                    error.fmt(f)?;
                }
                f.write_str("])")
            }
            DeclMacroExpansionError::DefSyntax => f.write_str("DeclMacroExpansionError.DefSyntax"),
            DeclMacroExpansionError::TooLargeExpansion => {
                f.write_str("DeclMacroExpansionError.TooLargeExpansion")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MacroMatchingError {
    pub offset_in_call_body: i32,
    pub kind: MacroMatchingErrorKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MacroMatchingErrorKind {
    PatternSyntax,
    ExtraInput,
    EndOfInput,
    UnmatchedToken {
        expected_token_type: String,
        expected_token_text: String,
        actual_token_type: String,
        actual_token_text: String,
    },
    FragmentIsNotParsed {
        variable_name: String,
        kind: FragmentKind,
    },
    EmptyGroup,
    TooFewGroupElements,
    Nesting {
        variable_name: String,
    },
}

impl MacroMatchingError {
    pub fn new(offset_in_call_body: i32, kind: MacroMatchingErrorKind) -> Self {
        MacroMatchingError {
            offset_in_call_body,
            kind,
        }
    }

    pub fn pattern_syntax(offset_in_call_body: i32) -> Self {
        Self::new(offset_in_call_body, MacroMatchingErrorKind::PatternSyntax)
    }

    pub fn extra_input(offset_in_call_body: i32) -> Self {
        Self::new(offset_in_call_body, MacroMatchingErrorKind::ExtraInput)
    }

    pub fn end_of_input(offset_in_call_body: i32) -> Self {
        Self::new(offset_in_call_body, MacroMatchingErrorKind::EndOfInput)
    }

    pub fn unmatched_token(
        offset_in_call_body: i32,
        expected_token_type: String,
        expected_token_text: String,
        actual_token_type: String,
        actual_token_text: String,
    ) -> Self {
        Self::new(
            offset_in_call_body,
            MacroMatchingErrorKind::UnmatchedToken {
                expected_token_type,
                expected_token_text,
                actual_token_type,
                actual_token_text,
            },
        )
    }

    pub fn fragment_is_not_parsed(
        offset_in_call_body: i32,
        variable_name: String,
        kind: FragmentKind,
    ) -> Self {
        Self::new(
            offset_in_call_body,
            MacroMatchingErrorKind::FragmentIsNotParsed {
                variable_name,
                kind,
            },
        )
    }

    pub fn empty_group(offset_in_call_body: i32) -> Self {
        Self::new(offset_in_call_body, MacroMatchingErrorKind::EmptyGroup)
    }

    pub fn too_few_group_elements(offset_in_call_body: i32) -> Self {
        Self::new(
            offset_in_call_body,
            MacroMatchingErrorKind::TooFewGroupElements,
        )
    }

    pub fn nesting(offset_in_call_body: i32, variable_name: String) -> Self {
        Self::new(
            offset_in_call_body,
            MacroMatchingErrorKind::Nesting { variable_name },
        )
    }
}

impl fmt::Display for MacroMatchingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let offset = self.offset_in_call_body;
        match &self.kind {
            MacroMatchingErrorKind::PatternSyntax => {
                write!(f, "PatternSyntax(offsetInCallBody={offset})")
            }
            MacroMatchingErrorKind::ExtraInput => {
                write!(f, "ExtraInput(offsetInCallBody={offset})")
            }
            MacroMatchingErrorKind::EndOfInput => {
                write!(f, "EndOfInput(offsetInCallBody={offset})")
            }
            MacroMatchingErrorKind::UnmatchedToken {
                expected_token_type,
                expected_token_text,
                actual_token_type,
                actual_token_text,
            } => write!(
                f,
                "MacroMatchingError.UnmatchedToken({expected_token_type}(`{expected_token_text}`) != \
                 {actual_token_type}(`{actual_token_text}`))"
            ),
            MacroMatchingErrorKind::FragmentIsNotParsed {
                variable_name,
                kind,
            } => write!(
                f,
                "MacroMatchingError.FragmentIsNotParsed({variable_name}, {kind:?})"
            ),
            MacroMatchingErrorKind::EmptyGroup => {
                write!(f, "EmptyGroup(offsetInCallBody={offset})")
            }
            MacroMatchingErrorKind::TooFewGroupElements => {
                write!(f, "TooFewGroupElements(offsetInCallBody={offset})")
            }
            MacroMatchingErrorKind::Nesting { variable_name } => {
                write!(f, "MacroMatchingError.Nesting({variable_name})")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ProcMacroExpansionError {
    /// An error occurred on the proc macro expander side. This usually means a panic from a
    /// proc-macro.
    ServerSideError(String),
    /// The proc macro expander process exited before answering the request.
    /// This can indicate an issue with the procedural macro (a segfault or
    /// `std::process::exit()` call) or an issue with the proc macro expander process, for
    /// example it was killed by a user or OOM-killed.
    ProcessAborted(i32),
    /// An I/O error thrown during communicating with the proc macro expander (this includes
    /// possible OS errors and JSON serialization/deserialization errors).
    /// The error is logged.
    IoExceptionThrown,
    Timeout(u64),
    UnsupportedExpanderVersion(i32),
    CantRunExpander,
    ExecutableNotFound,
    ProcMacroExpansionIsDisabled,
}

impl fmt::Display for ProcMacroExpansionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProcMacroExpansionError::ServerSideError(message) => write!(
                f,
                "ProcMacroExpansionError.ServerSideError(message = \"{message}\")"
            ),
            ProcMacroExpansionError::ProcessAborted(exit_code) => {
                write!(f, "ProcessAborted(exitCode={exit_code})")
            }
            ProcMacroExpansionError::IoExceptionThrown => {
                f.write_str("ProcMacroExpansionError.IOExceptionThrown")
            }
            ProcMacroExpansionError::Timeout(timeout) => write!(f, "Timeout(timeout={timeout})"),
            ProcMacroExpansionError::UnsupportedExpanderVersion(version) => {
                write!(f, "UnsupportedExpanderVersion(version={version})")
            }
            ProcMacroExpansionError::CantRunExpander => {
                f.write_str("ProcMacroExpansionError.CantRunExpander")
            }
            ProcMacroExpansionError::ExecutableNotFound => {
                f.write_str("ProcMacroExpansionError.ExecutableNotFound")
            }
            ProcMacroExpansionError::ProcMacroExpansionIsDisabled => {
                f.write_str("ProcMacroExpansionError.ProcMacroExpansionIsDisabled")
            }
        }
    }
}

pub trait MacroExpansionErrorDataOutputExt: Write {
    fn write_macro_expansion_error(&mut self, err: &MacroExpansionError) -> io::Result<()> {
        let ordinal: u8 = match err {
            MacroExpansionError::Decl(DeclMacroExpansionError::Matching(_)) => 0,
            MacroExpansionError::Decl(DeclMacroExpansionError::DefSyntax) => 1,
            MacroExpansionError::Proc(ProcMacroExpansionError::ServerSideError(_)) => 2,
            MacroExpansionError::Proc(ProcMacroExpansionError::ProcessAborted(_)) => 3,
            MacroExpansionError::Proc(ProcMacroExpansionError::IoExceptionThrown) => 4,
            MacroExpansionError::Proc(ProcMacroExpansionError::Timeout(_)) => 5,
            MacroExpansionError::Proc(ProcMacroExpansionError::UnsupportedExpanderVersion(_)) => 6,
            MacroExpansionError::Proc(ProcMacroExpansionError::CantRunExpander) => 7,
            MacroExpansionError::Proc(ProcMacroExpansionError::ExecutableNotFound) => 8,
            MacroExpansionError::Proc(ProcMacroExpansionError::ProcMacroExpansionIsDisabled) => 9,
            MacroExpansionError::Builtin => 10,
            MacroExpansionError::Decl(DeclMacroExpansionError::TooLargeExpansion) => 11,
        };
        self.write_all(&[ordinal])?;

        match err {
            MacroExpansionError::Decl(DeclMacroExpansionError::Matching(errors)) => {
                let size = i32::try_from(errors.len())
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
                self.write_var_int(size)?;
                for error in errors {
                    save_matching_error(self, error)?;
                }
            }
            MacroExpansionError::Proc(ProcMacroExpansionError::ServerSideError(message)) => {
                write_utf(self, message)?;
            }
            MacroExpansionError::Proc(ProcMacroExpansionError::ProcessAborted(exit_code)) => {
                self.write_all(&exit_code.to_be_bytes())?;
            }
            MacroExpansionError::Proc(ProcMacroExpansionError::Timeout(timeout)) => {
                self.write_all(&timeout.to_be_bytes())?;
            }
            MacroExpansionError::Proc(ProcMacroExpansionError::UnsupportedExpanderVersion(
                version,
            )) => {
                self.write_all(&version.to_be_bytes())?;
            }
            _ => {}
        }
        Ok(())
    }
}

impl<W: Write + ?Sized> MacroExpansionErrorDataOutputExt for W {}

pub trait MacroExpansionErrorDataInputExt: Read {
    fn read_macro_expansion_error(&mut self) -> io::Result<MacroExpansionError> {
        let ordinal = read_u8(self)?;
        Ok(match ordinal {
            0 => {
                let size = self.read_var_int()?;
                let errors = (0..size)
                    .map(|_| read_matching_error(self))
                    .collect::<io::Result<_>>()?;
                DeclMacroExpansionError::Matching(errors).into()
            }
            1 => DeclMacroExpansionError::DefSyntax.into(),
            2 => ProcMacroExpansionError::ServerSideError(read_utf(self)?).into(),
            3 => ProcMacroExpansionError::ProcessAborted(read_i32(self)?).into(),
            4 => ProcMacroExpansionError::IoExceptionThrown.into(),
            5 => {
                let mut bytes = [0; 8];
                self.read_exact(&mut bytes)?;
                ProcMacroExpansionError::Timeout(u64::from_be_bytes(bytes)).into()
            }
            6 => ProcMacroExpansionError::UnsupportedExpanderVersion(read_i32(self)?).into(),
            7 => ProcMacroExpansionError::CantRunExpander.into(),
            8 => ProcMacroExpansionError::ExecutableNotFound.into(),
            9 => ProcMacroExpansionError::ProcMacroExpansionIsDisabled.into(),
            10 => MacroExpansionError::Builtin,
            11 => DeclMacroExpansionError::TooLargeExpansion.into(),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("Unknown expansion error code {ordinal}"),
                ));
            }
        })
    }
}

impl<R: Read + ?Sized> MacroExpansionErrorDataInputExt for R {}

fn save_matching_error<W: Write + ?Sized>(
    out: &mut W,
    value: &MacroMatchingError,
) -> io::Result<()> {
    let ordinal: u8 = match value.kind {
        MacroMatchingErrorKind::PatternSyntax => 0,
        MacroMatchingErrorKind::ExtraInput => 1,
        MacroMatchingErrorKind::EndOfInput => 2,
        MacroMatchingErrorKind::UnmatchedToken { .. } => 3,
        MacroMatchingErrorKind::FragmentIsNotParsed { .. } => 4,
        MacroMatchingErrorKind::EmptyGroup => 5,
        MacroMatchingErrorKind::TooFewGroupElements => 6,
        MacroMatchingErrorKind::Nesting { .. } => 7,
    };
    out.write_all(&[ordinal])?;
    out.write_var_int(value.offset_in_call_body)?;

    match &value.kind {
        MacroMatchingErrorKind::UnmatchedToken {
            expected_token_type,
            expected_token_text,
            actual_token_type,
            actual_token_text,
        } => {
            write_utf(out, expected_token_type)?;
            write_utf(out, expected_token_text)?;
            write_utf(out, actual_token_type)?;
            write_utf(out, actual_token_text)?;
        }
        MacroMatchingErrorKind::FragmentIsNotParsed {
            variable_name,
            kind,
        } => {
            write_utf(out, variable_name)?;
            out.write_enum(*kind)?;
        }
        MacroMatchingErrorKind::Nesting { variable_name } => write_utf(out, variable_name)?,
        _ => {}
    }
    Ok(())
}

fn read_matching_error<R: Read + ?Sized>(input: &mut R) -> io::Result<MacroMatchingError> {
    let ordinal = read_u8(input)?;
    let offset_in_call_body = input.read_var_int()?;

    let kind = match ordinal {
        0 => MacroMatchingErrorKind::PatternSyntax,
        1 => MacroMatchingErrorKind::ExtraInput,
        2 => MacroMatchingErrorKind::EndOfInput,
        3 => MacroMatchingErrorKind::UnmatchedToken {
            expected_token_type: read_utf(input)?,
            expected_token_text: read_utf(input)?,
            actual_token_type: read_utf(input)?,
            actual_token_text: read_utf(input)?,
        },
        4 => MacroMatchingErrorKind::FragmentIsNotParsed {
            variable_name: read_utf(input)?,
            kind: input.read_enum()?,
        },
        5 => MacroMatchingErrorKind::EmptyGroup,
        6 => MacroMatchingErrorKind::TooFewGroupElements,
        7 => MacroMatchingErrorKind::Nesting {
            variable_name: read_utf(input)?,
        },
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Unknown matching error code {ordinal}"),
            ));
        }
    };
    Ok(MacroMatchingError {
        offset_in_call_body,
        kind,
    })
}

/// Strings shorter than this are written as a length byte followed by the bytes themselves.
const SHORT_STRING_THRESHOLD: usize = 255;
const LONG_STRING_MARKER: u8 = 0xFF;

fn write_utf<W: Write + ?Sized>(out: &mut W, value: &str) -> io::Result<()> {
    if value.len() < SHORT_STRING_THRESHOLD {
        out.write_all(&[value.len() as u8])?;
    } else {
        let len = i32::try_from(value.len())
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        out.write_all(&[LONG_STRING_MARKER])?;
        out.write_var_int(len)?;
    }
    out.write_all(value.as_bytes())
}

fn read_utf<R: Read + ?Sized>(input: &mut R) -> io::Result<String> {
    let first = read_u8(input)?;
    let len = if first == LONG_STRING_MARKER {
        usize::try_from(input.read_var_int()?)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
    } else {
        usize::from(first)
    };
    let mut bytes = Vec::new();
    input.take(len as u64).read_to_end(&mut bytes)?;
    if bytes.len() != len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    String::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn read_u8<R: Read + ?Sized>(input: &mut R) -> io::Result<u8> {
    let mut byte = [0];
    input.read_exact(&mut byte)?;
    Ok(byte[0])
}

fn read_i32<R: Read + ?Sized>(input: &mut R) -> io::Result<i32> {
    let mut bytes = [0; 4];
    input.read_exact(&mut bytes)?;
    Ok(i32::from_be_bytes(bytes))
}
