//! Ported from intellij-rust: src/main/kotlin/org/rust/openapiext/RsProcessResult.kt

use std::fmt;
use std::io;

use crate::openapiext::command_line_ext::ProcessOutput;

pub type RsProcessResult<T> = Result<T, RsProcessExecutionException>;

#[derive(Debug, thiserror::Error)]
pub enum RsProcessExecutionOrDeserializationException {
    #[error(transparent)]
    Deserialization(#[from] RsDeserializationException),
    #[error(transparent)]
    Execution(#[from] RsProcessExecutionException),
}

#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct RsDeserializationException(#[from] pub serde_json::Error);

/// A failure to run a process to successful completion.
#[derive(Debug)]
pub struct RsProcessExecutionException {
    pub command_line_string: String,
    pub kind: RsProcessExecutionExceptionKind,
}

#[derive(Debug)]
pub enum RsProcessExecutionExceptionKind {
    /// The process could not be started.
    Start(io::Error),
    Canceled {
        output: ProcessOutput,
        message: String,
    },
    Timeout {
        output: ProcessOutput,
    },
    /// The process exited with a non-zero exit code.
    ProcessAborted {
        output: ProcessOutput,
    },
}

impl RsProcessExecutionException {
    pub fn start(command_line_string: String, cause: io::Error) -> RsProcessExecutionException {
        RsProcessExecutionException {
            command_line_string,
            kind: RsProcessExecutionExceptionKind::Start(cause),
        }
    }

    /// A cancelled process; `message` defaults to [`RsProcessExecutionException::error_message`].
    pub fn canceled(
        command_line_string: String,
        output: ProcessOutput,
        message: Option<String>,
    ) -> RsProcessExecutionException {
        let message = message.unwrap_or_else(|| {
            RsProcessExecutionException::error_message(&command_line_string, &output)
        });
        RsProcessExecutionException {
            command_line_string,
            kind: RsProcessExecutionExceptionKind::Canceled { output, message },
        }
    }

    pub fn timeout(
        command_line_string: String,
        output: ProcessOutput,
    ) -> RsProcessExecutionException {
        RsProcessExecutionException {
            command_line_string,
            kind: RsProcessExecutionExceptionKind::Timeout { output },
        }
    }

    pub fn process_aborted(
        command_line_string: String,
        output: ProcessOutput,
    ) -> RsProcessExecutionException {
        RsProcessExecutionException {
            command_line_string,
            kind: RsProcessExecutionExceptionKind::ProcessAborted { output },
        }
    }

    pub fn error_message(command_line_string: &str, output: &ProcessOutput) -> String {
        format!(
            "Execution failed (exit code {}).\n{command_line_string}\nstdout : {}\nstderr : {}",
            output.exit_code, output.stdout, output.stderr
        )
    }

    /// The output of the process, unless it failed to start.
    pub fn output(&self) -> Option<&ProcessOutput> {
        match &self.kind {
            RsProcessExecutionExceptionKind::Start(_) => None,
            RsProcessExecutionExceptionKind::Canceled { output, .. }
            | RsProcessExecutionExceptionKind::Timeout { output }
            | RsProcessExecutionExceptionKind::ProcessAborted { output } => Some(output),
        }
    }
}

impl fmt::Display for RsProcessExecutionException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            RsProcessExecutionExceptionKind::Start(cause) => fmt::Display::fmt(cause, f),
            RsProcessExecutionExceptionKind::Canceled { message, .. } => f.write_str(message),
            RsProcessExecutionExceptionKind::Timeout { output }
            | RsProcessExecutionExceptionKind::ProcessAborted { output } => f.write_str(
                &RsProcessExecutionException::error_message(&self.command_line_string, output),
            ),
        }
    }
}

impl std::error::Error for RsProcessExecutionException {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.kind {
            RsProcessExecutionExceptionKind::Start(cause) => Some(cause),
            _ => None,
        }
    }
}

pub trait RsProcessResultExt {
    /// Treats every process that was started as a success, keeping only start failures as
    /// errors.
    fn ignore_exit_code(self) -> RsProcessResult<ProcessOutput>;
}

impl RsProcessResultExt for RsProcessResult<ProcessOutput> {
    fn ignore_exit_code(self) -> RsProcessResult<ProcessOutput> {
        match self {
            Ok(output) => Ok(output),
            Err(error) => match error.kind {
                RsProcessExecutionExceptionKind::Start(_) => Err(error),
                RsProcessExecutionExceptionKind::Canceled { output, .. }
                | RsProcessExecutionExceptionKind::Timeout { output }
                | RsProcessExecutionExceptionKind::ProcessAborted { output } => Ok(output),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(exit_code: i32) -> ProcessOutput {
        ProcessOutput {
            stdout: "out".to_owned(),
            stderr: "err".to_owned(),
            exit_code,
            is_timeout: false,
            is_cancelled: false,
        }
    }

    #[test]
    fn messages() {
        let aborted =
            RsProcessExecutionException::process_aborted("cargo build".to_owned(), output(101));
        assert_eq!(
            aborted.to_string(),
            "Execution failed (exit code 101).\ncargo build\nstdout : out\nstderr : err"
        );
        let canceled = RsProcessExecutionException::canceled(
            "cargo".to_owned(),
            output(-1),
            Some("Command failed to start".to_owned()),
        );
        assert_eq!(canceled.to_string(), "Command failed to start");
    }

    #[test]
    fn ignore_exit_code() {
        let aborted: RsProcessResult<ProcessOutput> = Err(
            RsProcessExecutionException::process_aborted("cargo".to_owned(), output(1)),
        );
        assert_eq!(aborted.ignore_exit_code().unwrap().exit_code, 1);
        let start: RsProcessResult<ProcessOutput> = Err(RsProcessExecutionException::start(
            "cargo".to_owned(),
            io::Error::from(io::ErrorKind::NotFound),
        ));
        assert!(matches!(
            start.ignore_exit_code(),
            Err(RsProcessExecutionException {
                kind: RsProcessExecutionExceptionKind::Start(_),
                ..
            })
        ));
    }
}
