//! Ported from intellij-rust: src/main/kotlin/org/rust/openapiext/CommandLineExt.kt

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{RecvTimeoutError, Sender};

use crate::cancel::{CancellationToken, current_cancellation_token};
use crate::openapiext::rs_process_result::{RsProcessExecutionException, RsProcessResult};

const POLL_INTERVAL: Duration = Duration::from_millis(10);
const KILLED_PROCESS_OUTPUT_GRACE: Duration = Duration::from_millis(500);

/// The captured result of running a process, the equivalent of IntelliJ's `ProcessOutput`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    pub is_timeout: bool,
    pub is_cancelled: bool,
}

impl Default for ProcessOutput {
    fn default() -> ProcessOutput {
        ProcessOutput {
            stdout: String::new(),
            stderr: String::new(),
            exit_code: -1,
            is_timeout: false,
            is_cancelled: false,
        }
    }
}

impl ProcessOutput {
    pub fn is_success(&self) -> bool {
        !self.is_timeout && !self.is_cancelled && self.exit_code == 0
    }

    pub fn stdout_lines(&self) -> Vec<&str> {
        self.stdout.lines().collect()
    }

    pub fn stderr_lines(&self) -> Vec<&str> {
        self.stderr.lines().collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProcessOutputType {
    Stdout,
    Stderr,
}

/// Observes a running process from the thread running it. Text is reported line by line,
/// including line terminators.
pub trait ProcessListener {
    fn on_text_available(&self, _text: &str, _output_type: ProcessOutputType) {}

    fn process_terminated(&self, _exit_code: i32) {}
}

/// Creates a command running `path`, elevated with the platform's privilege escalation tool if
/// `with_sudo` is set.
pub fn general_command_line(path: &Path, with_sudo: bool, args: &[&str]) -> Command {
    let mut command = if with_sudo {
        let mut command = Command::new(if cfg!(target_os = "linux") {
            "pkexec"
        } else {
            "sudo"
        });
        command.arg(path);
        command
    } else {
        Command::new(path)
    };
    command.args(args);
    command
}

pub trait CommandLineExt {
    /// The command line as it would be typed into a shell, for logs and error messages.
    fn command_line_string(&self) -> String;

    fn with_work_directory(&mut self, path: Option<&Path>) -> &mut Self;

    /// Runs the process to completion under the cancellation token of the current thread,
    /// returning `None` if it could not be started.
    fn execute_with_timeout(
        &mut self,
        timeout_in_milliseconds: Option<u64>,
    ) -> Option<ProcessOutput>;

    /// Runs the process to completion, killing it when `owner` or the token of the current thread
    /// is cancelled or when the timeout elapses.
    fn execute(
        &mut self,
        owner: &CancellationToken,
        stdin: Option<&[u8]>,
        timeout_in_milliseconds: Option<u64>,
        listener: Option<&dyn ProcessListener>,
    ) -> RsProcessResult<ProcessOutput>;
}

impl CommandLineExt for Command {
    fn command_line_string(&self) -> String {
        std::iter::once(self.get_program())
            .chain(self.get_args())
            .map(|part| quote_parameter(&part.to_string_lossy()))
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn with_work_directory(&mut self, path: Option<&Path>) -> &mut Self {
        if let Some(path) = path {
            self.current_dir(path);
        }
        self
    }

    fn execute_with_timeout(
        &mut self,
        timeout_in_milliseconds: Option<u64>,
    ) -> Option<ProcessOutput> {
        let command_line_string = self.command_line_string();
        tracing::info!("Executing `{command_line_string}`");
        let child = match spawn_captured(self, false) {
            Ok(child) => child,
            Err(error) => {
                tracing::warn!("Failed to run executable: {error}");
                return None;
            }
        };
        let output = run_process(
            child,
            None,
            &CancellationToken::never(),
            timeout_in_milliseconds,
            None,
        );
        if !output.is_success() {
            tracing::warn!(
                "{}",
                RsProcessExecutionException::error_message(&command_line_string, &output)
            );
        }
        Some(output)
    }

    fn execute(
        &mut self,
        owner: &CancellationToken,
        stdin: Option<&[u8]>,
        timeout_in_milliseconds: Option<u64>,
        listener: Option<&dyn ProcessListener>,
    ) -> RsProcessResult<ProcessOutput> {
        let command_line_string = self.command_line_string();
        tracing::info!("Executing `{command_line_string}`");
        let mut child = match spawn_captured(self, stdin.is_some()) {
            Ok(child) => child,
            Err(error) => {
                tracing::warn!("Failed to run executable: {error}");
                return Err(RsProcessExecutionException::start(
                    command_line_string,
                    error,
                ));
            }
        };
        if owner.is_cancelled() {
            kill(&mut child);
            let output = ProcessOutput {
                is_cancelled: true,
                ..ProcessOutput::default()
            };
            return Err(RsProcessExecutionException::canceled(
                command_line_string,
                output,
                Some("Command failed to start".to_owned()),
            ));
        }
        let output = run_process(child, stdin, owner, timeout_in_milliseconds, listener);
        if output.is_cancelled {
            Err(RsProcessExecutionException::canceled(
                command_line_string,
                output,
                None,
            ))
        } else if output.is_timeout {
            Err(RsProcessExecutionException::timeout(
                command_line_string,
                output,
            ))
        } else if output.exit_code != 0 {
            Err(RsProcessExecutionException::process_aborted(
                command_line_string,
                output,
            ))
        } else {
            Ok(output)
        }
    }
}

fn quote_parameter(parameter: &str) -> String {
    if !parameter.is_empty() && !parameter.contains(|c: char| c.is_whitespace() || c == '"') {
        return parameter.to_owned();
    }
    format!("\"{}\"", parameter.replace('"', "\\\""))
}

fn spawn_captured(command: &mut Command, with_stdin: bool) -> io::Result<Child> {
    command
        .stdin(if with_stdin {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

fn kill(child: &mut Child) {
    // Don't attempt a graceful termination: Cargo can be SIGKILLed safely,
    // see https://github.com/rust-lang/cargo/issues/3566
    if let Err(error) = child.kill() {
        tracing::warn!("Failed to kill process {}: {error}", child.id());
    }
}

enum OutputEvent {
    Text(ProcessOutputType, String),
    Closed,
}

/// Waits for a process spawned with piped output, capturing stdout and stderr. The process is
/// killed when `owner` or the cancellation token of the current thread is cancelled, or when the
/// timeout elapses.
fn run_process(
    mut child: Child,
    stdin: Option<&[u8]>,
    owner: &CancellationToken,
    timeout_in_milliseconds: Option<u64>,
    listener: Option<&dyn ProcessListener>,
) -> ProcessOutput {
    let indicator = current_cancellation_token();
    let timeout = timeout_in_milliseconds.map(Duration::from_millis);
    if let (Some(mut pipe), Some(input)) = (child.stdin.take(), stdin) {
        let input = input.to_vec();
        spawn_helper("process input writer", move || {
            if let Err(error) = pipe.write_all(&input) {
                tracing::warn!("Failed to write process input: {error}");
            }
        });
    }
    let (sender, receiver) = crossbeam_channel::unbounded();
    let mut open_streams = 0;
    if let Some(pipe) = child.stdout.take() {
        let sender = sender.clone();
        open_streams += usize::from(spawn_helper("process stdout reader", move || {
            read_output(pipe, ProcessOutputType::Stdout, &sender)
        }));
    }
    if let Some(pipe) = child.stderr.take() {
        open_streams += usize::from(spawn_helper("process stderr reader", move || {
            read_output(pipe, ProcessOutputType::Stderr, &sender)
        }));
    }

    let mut output = ProcessOutput::default();
    let started = Instant::now();
    let mut status = None;
    let mut output_deadline = None;
    loop {
        if status.is_none() {
            match child.try_wait() {
                Ok(Some(exit_status)) => status = Some(exit_code(exit_status)),
                Ok(None) => {
                    let killed = output.is_cancelled || output.is_timeout;
                    if !killed && (owner.is_cancelled() || indicator.is_cancelled()) {
                        kill(&mut child);
                        output.is_cancelled = true;
                    } else if !killed && timeout.is_some_and(|timeout| started.elapsed() >= timeout)
                    {
                        kill(&mut child);
                        output.is_timeout = true;
                    }
                }
                Err(error) => {
                    tracing::warn!("Failed to wait for process {}: {error}", child.id());
                    status = Some(-1);
                }
            }
            if status.is_some() && (output.is_cancelled || output.is_timeout) {
                // Descendants of a killed process may keep its output open.
                output_deadline = Some(Instant::now() + KILLED_PROCESS_OUTPUT_GRACE);
            }
        }
        if status.is_some()
            && (open_streams == 0
                || output_deadline.is_some_and(|deadline| Instant::now() >= deadline))
        {
            break;
        }
        match receiver.recv_timeout(POLL_INTERVAL) {
            Ok(OutputEvent::Text(output_type, text)) => {
                if let Some(listener) = listener {
                    listener.on_text_available(&text, output_type);
                }
                match output_type {
                    ProcessOutputType::Stdout => output.stdout.push_str(&text),
                    ProcessOutputType::Stderr => output.stderr.push_str(&text),
                }
            }
            Ok(OutputEvent::Closed) => open_streams -= 1,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => open_streams = 0,
        }
    }
    output.exit_code = status.unwrap_or(-1);
    if let Some(listener) = listener {
        listener.process_terminated(output.exit_code);
    }
    output
}

fn spawn_helper(name: &str, f: impl FnOnce() + Send + 'static) -> bool {
    match thread::Builder::new().name(name.to_owned()).spawn(f) {
        Ok(_) => true,
        Err(error) => {
            tracing::warn!("Failed to spawn {name} thread: {error}");
            false
        }
    }
}

fn read_output(pipe: impl Read, output_type: ProcessOutputType, sender: &Sender<OutputEvent>) {
    let mut reader = BufReader::new(pipe);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) => break,
            Ok(_) => {
                let text = String::from_utf8_lossy(&line).into_owned();
                if sender.send(OutputEvent::Text(output_type, text)).is_err() {
                    return;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => {
                tracing::warn!("Failed to read process output: {error}");
                break;
            }
        }
    }
    if sender.send(OutputEvent::Closed).is_err() {
        tracing::debug!("process output closed after the process was abandoned");
    }
}

/// The exit code, or `128 + signal` for processes killed by a signal (like the JVM reports it).
fn exit_code(status: ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return 128 + signal;
        }
    }
    -1
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::cancel::CancellationSource;
    use crate::openapiext::rs_process_result::RsProcessExecutionExceptionKind;
    use parking_lot::Mutex;

    fn shell(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    #[derive(Default)]
    struct Recorder(Mutex<Vec<(String, ProcessOutputType)>>);

    impl ProcessListener for Recorder {
        fn on_text_available(&self, text: &str, output_type: ProcessOutputType) {
            self.0.lock().push((text.to_owned(), output_type));
        }
    }

    #[test]
    fn command_line_string() {
        let mut command = Command::new("cargo");
        command.args(["build", "--message-format", "json with spaces", "a\"b", ""]);
        assert_eq!(
            command.command_line_string(),
            r#"cargo build --message-format "json with spaces" "a\"b" """#
        );
    }

    #[test]
    fn captures_output() {
        let recorder = Recorder::default();
        let output = shell("echo out; echo err >&2; cat")
            .execute(
                &CancellationToken::never(),
                Some(b"input\n"),
                None,
                Some(&recorder),
            )
            .unwrap();
        assert_eq!(output.stdout, "out\ninput\n");
        assert_eq!(output.stderr, "err\n");
        assert!(output.is_success());
        assert!(
            recorder
                .0
                .lock()
                .contains(&("err\n".to_owned(), ProcessOutputType::Stderr))
        );
    }

    #[test]
    fn failures() {
        let aborted = shell("exit 3").execute(&CancellationToken::never(), None, None, None);
        let error = aborted.unwrap_err();
        assert!(matches!(
            error.kind,
            RsProcessExecutionExceptionKind::ProcessAborted { .. }
        ));
        assert_eq!(error.output().unwrap().exit_code, 3);

        let timeout = shell("sleep 5").execute(&CancellationToken::never(), None, Some(50), None);
        assert!(matches!(
            timeout.unwrap_err().kind,
            RsProcessExecutionExceptionKind::Timeout { .. }
        ));

        let source = CancellationSource::new();
        source.cancel();
        let canceled = shell("sleep 5")
            .execute(&source.token(), None, None, None)
            .unwrap_err();
        assert_eq!(canceled.to_string(), "Command failed to start");

        let start = Command::new("/nonexistent/rover-test-binary").execute(
            &CancellationToken::never(),
            None,
            None,
            None,
        );
        assert!(matches!(
            start.unwrap_err().kind,
            RsProcessExecutionExceptionKind::Start(_)
        ));
        assert_eq!(
            Command::new("/nonexistent/rover-test-binary").execute_with_timeout(None),
            None
        );

        let output = shell("exit 2").execute_with_timeout(Some(1000)).unwrap();
        assert_eq!(output.exit_code, 2);
        assert!(!output.is_success());
    }
}
