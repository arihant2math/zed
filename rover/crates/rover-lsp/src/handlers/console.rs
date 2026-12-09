//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/console/RsConsoleCommunication.kt
//!
//! The Rust REPL console: `evcxr` processes and the `rover/console/*` requests.

use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;

use camino::Utf8PathBuf;
use parking_lot::Mutex;
use rover_base::text::LineIndex;
use rustc_hash::FxHashMap;

use crate::convert;
use crate::handlers::{ExclusiveContext, Handled, RequestContext, SyncContext};
use crate::protocol::{
    ConsoleComplete, ConsoleCompleteParams, ConsoleEval, ConsoleEvalParams, ConsoleEvalResult,
    ConsoleOutput, ConsoleOutputParams, ConsoleRestart, ConsoleRestartResult,
    ConsoleSessionParams, ConsoleStart, ConsoleStartParams, ConsoleStartResult, ConsoleStop,
    ConsoleStopResult, ConsoleStream, ConsoleVariables, ConsoleVariablesResult,
    ExecutionFinished,
};
use crate::server::Notifier;

/// Marks the end of a successful execution in the output of `evcxr --ide-mode`.
pub const SUCCESS_EXECUTION_MARKER: char = '\u{0091}';
/// Marks the end of a failed execution in the output of `evcxr --ide-mode`.
pub const FAILED_EXECUTION_MARKER: char = '\u{0092}';
/// The prompt of the console.
pub const PROMPT: &str = ">> ";
/// The prompt of continuation lines.
pub const INDENT_PROMPT: &str = ".. ";

/// How to start `evcxr` for a console.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleLaunch {
    pub program: Utf8PathBuf,
    pub working_directory: Utf8PathBuf,
}

/// Why a console cannot start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConsoleLaunchError {
    NoCargoProject,
    NoToolchain,
    EvcxrNotInstalled,
}

impl ConsoleLaunchError {
    pub fn message(&self) -> &'static str {
        match self {
            ConsoleLaunchError::NoCargoProject => "No cargo project",
            ConsoleLaunchError::NoToolchain => "Rust toolchain is not defined",
            ConsoleLaunchError::EvcxrNotInstalled => "Evcxr executable not found",
        }
    }
}

/// Tracks executions in the output of `evcxr`, IntelliJ-Rust's `RsConsoleCommunication`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Communication {
    is_executing: bool,
    received_initial_prompt: bool,
    last_command: Option<String>,
}

/// An execution that ended, with the command it ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishedExecution {
    pub success: bool,
    pub command: Option<String>,
}

impl Default for Communication {
    fn default() -> Communication {
        Communication {
            is_executing: false,
            received_initial_prompt: true,
            last_command: None,
        }
    }
}

impl Communication {
    pub fn is_executing(&self) -> bool {
        self.is_executing
    }

    /// Starts executing `code`; `false` if the previous command is still running.
    pub fn on_execution_begin(&mut self, code: &str) -> bool {
        if self.is_executing {
            return false;
        }
        self.is_executing = true;
        let command = code.trim();
        self.last_command = (!command.is_empty()).then(|| command.to_owned());
        true
    }

    fn on_execution_end(&mut self, success: bool) -> Option<FinishedExecution> {
        if !self.received_initial_prompt {
            self.received_initial_prompt = true;
            return None;
        }
        let command = self.last_command.take();
        self.is_executing = false;
        Some(FinishedExecution { success, command })
    }

    /// Strips the execution markers and the bare prompt from a chunk of output, reporting the
    /// execution the chunk ends.
    pub fn process_text(&mut self, text: &str) -> (String, Option<FinishedExecution>) {
        let text = text.replace('\r', "");
        if text.contains(SUCCESS_EXECUTION_MARKER) {
            let finished = self.on_execution_end(true);
            (text.replace(SUCCESS_EXECUTION_MARKER, ""), finished)
        } else if text.contains(FAILED_EXECUTION_MARKER) {
            let finished = self.on_execution_end(false);
            (text.replace(FAILED_EXECUTION_MARKER, ""), finished)
        } else if text == PROMPT {
            (String::new(), None)
        } else {
            (text, None)
        }
    }
}

/// A running `evcxr` process.
struct ConsoleProcess {
    launch: ConsoleLaunch,
    child: Mutex<Child>,
    stdin: Mutex<Option<ChildStdin>>,
    communication: Mutex<Communication>,
    alive: Mutex<bool>,
}

impl ConsoleProcess {
    fn kill(&self) {
        self.stdin.lock().take();
        let mut child = self.child.lock();
        if let Err(error) = child.kill() {
            tracing::debug!("cannot kill evcxr: {error}");
        }
        let _ = child.wait();
    }
}

/// The running consoles by session id.
pub struct Consoles {
    notifier: Notifier,
    sessions: Mutex<FxHashMap<String, Arc<ConsoleProcess>>>,
}

impl Consoles {
    pub fn new(notifier: Notifier) -> Consoles {
        Consoles {
            notifier,
            sessions: Mutex::new(FxHashMap::default()),
        }
    }

    fn get(&self, session_id: &str) -> Option<Arc<ConsoleProcess>> {
        self.sessions.lock().get(session_id).cloned()
    }

    /// Starts `evcxr` as described by `launch` for the session `session_id`.
    pub fn start(&self, session_id: &str, launch: ConsoleLaunch) -> std::io::Result<()> {
        #[allow(
            clippy::disallowed_methods,
            reason = "the console talks to evcxr through blocking pipes on threads of its own"
        )]
        let mut child = Command::new(&launch.program)
            .args(["--ide-mode", "--disable-readline", "--opt", "0"])
            .current_dir(&launch.working_directory)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let process = Arc::new(ConsoleProcess {
            launch,
            child: Mutex::new(child),
            stdin: Mutex::new(stdin),
            communication: Mutex::new(Communication::default()),
            alive: Mutex::new(true),
        });
        self.sessions
            .lock()
            .insert(session_id.to_owned(), process.clone());
        if let Some(stderr) = stderr {
            self.spawn_reader(session_id, &process, stderr, ConsoleStream::Stderr, false);
        }
        if let Some(stdout) = stdout {
            self.spawn_reader(session_id, &process, stdout, ConsoleStream::Stdout, true);
        }
        Ok(())
    }

    fn spawn_reader(
        &self,
        session_id: &str,
        process: &Arc<ConsoleProcess>,
        mut reader: impl Read + Send + 'static,
        stream: ConsoleStream,
        reports_exit: bool,
    ) {
        let notifier = self.notifier.clone();
        let process = process.clone();
        let session_id = session_id.to_owned();
        let spawned = std::thread::Builder::new()
            .name(format!("rover-console-{session_id}-{stream:?}"))
            .spawn(move || {
                let mut buffer = [0u8; 8192];
                let mut pending = Vec::new();
                loop {
                    let read = match reader.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(read) => read,
                    };
                    pending.extend_from_slice(&buffer[..read]);
                    let valid = match std::str::from_utf8(&pending) {
                        Ok(text) => text.len(),
                        Err(error) if error.error_len().is_none() => error.valid_up_to(),
                        Err(error) => error.valid_up_to() + error.error_len().unwrap_or(1),
                    };
                    let chunk: Vec<u8> = pending.drain(..valid).collect();
                    let text = String::from_utf8_lossy(&chunk);
                    let (text, finished) = process.communication.lock().process_text(&text);
                    output(&notifier, &session_id, stream, text, finished.as_ref());
                    if let Some(finished) = finished {
                        notifier.console_executed(&session_id, finished);
                    }
                }
                if !reports_exit {
                    return;
                }
                let status = loop {
                    match process.child.lock().try_wait() {
                        Ok(None) => {}
                        status => break status.ok().flatten(),
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                };
                *process.alive.lock() = false;
                let was_executing = process.communication.lock().is_executing();
                let text = match status.and_then(|status| status.code()) {
                    Some(code) => format!("\nProcess finished with exit code {code}\n"),
                    None => "\nProcess finished\n".to_owned(),
                };
                let finished = was_executing.then_some(FinishedExecution {
                    success: false,
                    command: None,
                });
                output(
                    &notifier,
                    &session_id,
                    ConsoleStream::System,
                    text,
                    finished.as_ref(),
                );
            });
        if let Err(error) = spawned {
            tracing::error!("cannot read the output of evcxr: {error}");
        }
    }

    /// Sends `code` to the console; `false` if it is not running or still executing.
    pub fn eval(&self, session_id: &str, code: &str) -> bool {
        let Some(process) = self.get(session_id) else {
            return false;
        };
        if !*process.alive.lock() {
            return false;
        }
        if !process.communication.lock().on_execution_begin(code) {
            return false;
        }
        let line = format!("{}\n", code.replace('\n', "\u{2028}"));
        let written = match process.stdin.lock().as_mut() {
            Some(stdin) => stdin
                .write_all(line.as_bytes())
                .and_then(|()| stdin.flush())
                .is_ok(),
            None => false,
        };
        if !written {
            *process.communication.lock() = Communication::default();
        }
        written
    }

    /// Kills the console, returning how it was started.
    pub fn stop(&self, session_id: &str) -> Option<ConsoleLaunch> {
        let process = self.sessions.lock().remove(session_id)?;
        process.kill();
        Some(process.launch.clone())
    }

    pub fn is_running(&self, session_id: &str) -> bool {
        self.get(session_id)
            .is_some_and(|process| *process.alive.lock())
    }

    pub fn contains(&self, session_id: &str) -> bool {
        self.sessions.lock().contains_key(session_id)
    }

    pub fn stop_all(&self) {
        let sessions = std::mem::take(&mut *self.sessions.lock());
        for process in sessions.values() {
            process.kill();
        }
    }
}

fn output(
    notifier: &Notifier,
    session_id: &str,
    stream: ConsoleStream,
    text: String,
    finished: Option<&FinishedExecution>,
) {
    if text.is_empty() && finished.is_none() {
        return;
    }
    notifier.notify::<ConsoleOutput>(ConsoleOutputParams {
        session_id: session_id.to_owned(),
        stream,
        text,
        execution_finished: finished.map(|finished| ExecutionFinished {
            success: finished.success,
        }),
    });
}

fn start_console(
    cx: &SyncContext<'_>,
    launch: Result<ConsoleLaunch, ConsoleLaunchError>,
) -> ConsoleStartResult {
    let session_id = cx.state.next_id();
    let launch = match launch {
        Ok(launch) => launch,
        Err(error) => {
            return ConsoleStartResult {
                session_id,
                evcxr_installed: error != ConsoleLaunchError::EvcxrNotInstalled,
                error: Some(error.message().to_owned()),
            };
        }
    };
    match cx.state.consoles.start(&session_id, launch) {
        Ok(()) => {
            cx.hooks.console_opened(cx.db, &session_id);
            ConsoleStartResult {
                session_id,
                evcxr_installed: true,
                error: None,
            }
        }
        Err(error) => ConsoleStartResult {
            session_id,
            evcxr_installed: true,
            error: Some(format!("Can't start evcxr.\n{error}")),
        },
    }
}

pub(crate) fn start(cx: &SyncContext<'_>, params: ConsoleStartParams) -> Handled<ConsoleStart> {
    let launch = cx
        .hooks
        .console_launch(cx.db, params.manifest_path.as_deref());
    Ok(start_console(cx, launch))
}

pub(crate) fn eval(cx: &SyncContext<'_>, params: ConsoleEvalParams) -> Handled<ConsoleEval> {
    Ok(ConsoleEvalResult {
        accepted: cx.state.consoles.eval(&params.session_id, &params.code),
    })
}

pub(crate) fn stop(cx: &SyncContext<'_>, params: ConsoleSessionParams) -> Handled<ConsoleStop> {
    let stopped = cx.state.consoles.stop(&params.session_id).is_some();
    if stopped {
        cx.hooks.console_closed(&params.session_id);
    }
    Ok(ConsoleStopResult { stopped })
}

pub(crate) fn restart(
    cx: &SyncContext<'_>,
    params: ConsoleSessionParams,
) -> Handled<ConsoleRestart> {
    let launch = match cx.state.consoles.stop(&params.session_id) {
        Some(launch) => {
            cx.hooks.console_closed(&params.session_id);
            Ok(launch)
        }
        None => cx.hooks.console_launch(cx.db, None),
    };
    let started = start_console(cx, launch);
    if let Some(error) = &started.error {
        cx.state.notifier.notify::<ConsoleOutput>(ConsoleOutputParams {
            session_id: started.session_id.clone(),
            stream: ConsoleStream::System,
            text: format!("{error}\n"),
            execution_finished: None,
        });
    }
    Ok(ConsoleRestartResult {
        session_id: started.session_id,
    })
}

pub(crate) fn variables(
    cx: &RequestContext<'_, '_>,
    params: ConsoleSessionParams,
) -> Handled<ConsoleVariables> {
    Ok(ConsoleVariablesResult {
        items: cx.hooks.console_variables(cx.db, &params.session_id),
    })
}

pub(crate) fn complete(
    cx: &ExclusiveContext<'_>,
    params: ConsoleCompleteParams,
) -> Handled<ConsoleComplete> {
    let line_index = LineIndex::new(&params.code);
    let offset = convert::offset(&line_index, params.position);
    Ok(cx
        .hooks
        .console_complete(cx.sandbox, &params.session_id, &params.code, offset)
        .unwrap_or_default())
}
