//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/proc/ProcMacroServerPool.kt

use std::fs;
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Weak};
use std::thread;
use std::time::{Duration, Instant};

use camino::Utf8PathBuf;
use crossbeam_channel::{Receiver, RecvTimeoutError, SendTimeoutError, Sender};
use indexmap::IndexMap;
use parking_lot::{Condvar, Mutex};
use rover_base::bundle::RsBundle;
use rover_base::cancel::check_canceled_current;
use rover_base::notifications::{Notification, NotificationSeverity, NotificationSink};
use rover_base::openapiext::rs_path_manager::RsPathManager;
use rover_base::openapiext::utils::is_unit_test_mode;
use rover_base::stdext::{CancellableOnceLock, await_with_check_cancelled};
use rover_cargo::toolchain::rs_toolchain_base::{
    RsToolchainBase, find_proc_macro_expander_executable_path,
};
use rover_cargo::toolchain::{BacktraceMode, EnvironmentVariablesData};
use serde::Deserialize;

use super::pro_macro_expander_version::ProMacroExpanderVersion;
use super::process_aborted_exception::ProcessAbortedException;
use super::process_creation_exception::ProcessCreationException;
use super::request::{Request, ServerConfig, SpanMode};
use super::response::Response;

const POOL_SIZE: usize = 4;
const VERSION_CHECK_TIMEOUT: Duration = Duration::from_millis(10_000);
const MAX_IDLE: Duration = Duration::from_millis(60_000);
const CANCELLATION_CHECK_INTERVAL: Duration = Duration::from_millis(10);

type CommandFactory = dyn Fn() -> Command + Send + Sync;

/// A bounded pool of proc macro expander processes (`rust-analyzer-proc-macro-srv` or
/// `intellij-rust-native-helper`) speaking the JSON-lines protocol over stdio.
///
/// Requests are served by up to [`POOL_SIZE`] processes in parallel. Processes are spawned
/// lazily, killed after a minute of inactivity, and respawned when they crash or time out.
pub struct ProcMacroServerPool {
    needs_version_check: bool,
    pool: Arc<Pool>,
    expander_version: CancellableOnceLock<Result<ProMacroExpanderVersion, RequestSendError>>,
    unsupported_version_notified: AtomicBool,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum RequestSendError {
    #[error(transparent)]
    ProcessCreation(Arc<ProcessCreationException>),
    #[error(transparent)]
    Io(Arc<io::Error>),
    #[error("the proc macro expander did not respond in time")]
    Timeout,
    #[error("unknown proc macro expander version {0}")]
    UnknownVersion(i32),
}

impl ProcMacroServerPool {
    pub fn new(
        toolchain: Arc<dyn RsToolchainBase>,
        needs_version_check: bool,
        expander_executable: PathBuf,
    ) -> ProcMacroServerPool {
        ProcMacroServerPool::with_command(needs_version_check, move || {
            expander_command(&*toolchain, &expander_executable)
        })
    }

    /// A pool of processes started by the commands built by `command`.
    pub fn with_command(
        needs_version_check: bool,
        command: impl Fn() -> Command + Send + Sync + 'static,
    ) -> ProcMacroServerPool {
        ProcMacroServerPool {
            needs_version_check,
            pool: Pool::new(POOL_SIZE, Box::new(command)),
            expander_version: CancellableOnceLock::new(),
            unsupported_version_notified: AtomicBool::new(false),
        }
    }

    pub fn request_expander_version(&self) -> Result<ProMacroExpanderVersion, RequestSendError> {
        if !self.needs_version_check {
            return Ok(ProMacroExpanderVersion::NoVersionCheckVersion);
        }
        self.expander_version
            .get_or_init(|| {
                let response =
                    self.send_inner(Request::ApiVersionCheck {}, VERSION_CHECK_TIMEOUT)?;
                let Response::ApiVersionCheck(version) = response else {
                    return Err(unexpected_response());
                };
                let version = version as i32;
                ProMacroExpanderVersion::from(i64::from(version))
                    .ok_or(RequestSendError::UnknownVersion(version))
            })
            .clone()
    }

    /// Sends `request` to a process configured for the span mode of the expander version
    /// (see [`ProMacroExpanderVersion::span_mode`]).
    pub fn send(&self, request: Request, timeout: Duration) -> Result<Response, RequestSendError> {
        let span_mode = self.request_expander_version()?.span_mode();
        let mut io = self.alloc()?;
        let process = io.process();
        if process.span_mode != span_mode {
            let config = ServerConfig { span_mode };
            match process
                .send(Request::SetConfig(config), timeout)
                .map_err(RequestSendError::from)?
            {
                Response::SetConfig(actual) if actual == config => process.span_mode = span_mode,
                response => {
                    tracing::warn!("Unexpected response to a `SetConfig` request: {response:?}");
                    process.shared.dispose();
                    return Err(unexpected_response());
                }
            }
        }
        process
            .send(request, timeout)
            .map_err(RequestSendError::from)
    }

    fn send_inner(
        &self,
        request: Request,
        timeout: Duration,
    ) -> Result<Response, RequestSendError> {
        self.alloc()?
            .process()
            .send(request, timeout)
            .map_err(RequestSendError::from)
    }

    fn alloc(&self) -> Result<PooledProcess<'_>, RequestSendError> {
        self.pool
            .alloc()
            .map_err(|e| RequestSendError::ProcessCreation(Arc::new(e)))
    }

    /// Tells the user that the proc macro server speaks an unsupported protocol `version`, once
    /// per pool.
    pub fn notify_unsupported_version(&self, notifications: &dyn NotificationSink, version: i32) {
        if self
            .unsupported_version_notified
            .swap(true, Ordering::Relaxed)
        {
            return;
        }
        notifications.notify(Notification::new(
            RsBundle::message(
                "notification.title.unsupported.proc.macro.expander.version",
                &[],
            ),
            RsBundle::message(
                "notification.content.unsupported.proc.macro.expander.version",
                &[&version, &ProMacroExpanderVersion::LATEST.number()],
            ),
            NotificationSeverity::Warning,
        ));
    }

    pub fn find_expander_executable_path(
        toolchain: &dyn RsToolchainBase,
        sysroot: &str,
    ) -> Option<PathBuf> {
        find_proc_macro_expander_executable_path(toolchain, sysroot)
            .map(Utf8PathBuf::into_std_path_buf)
    }
}

impl std::fmt::Debug for ProcMacroServerPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProcMacroServerPool")
            .field("needs_version_check", &self.needs_version_check)
            .finish_non_exhaustive()
    }
}

fn unexpected_response() -> RequestSendError {
    RequestSendError::Io(Arc::new(io::Error::new(
        io::ErrorKind::InvalidData,
        "unexpected response kind",
    )))
}

static WORKING_DIR: LazyLock<Utf8PathBuf> = LazyLock::new(|| {
    let dir = RsPathManager::temp_plugin_dir_in_system().join("proc-macro-expander-pwd");
    let prepared = fs::create_dir_all(&dir).and_then(|()| {
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.is_dir() {
                fs::remove_dir_all(path)?;
            } else {
                fs::remove_file(path)?;
            }
        }
        Ok(())
    });
    match prepared.map(|()| Utf8PathBuf::from_path_buf(dir)) {
        Ok(Ok(dir)) => dir,
        Ok(Err(dir)) => {
            tracing::error!(
                "non UTF-8 proc macro expander working directory {}",
                dir.display()
            );
            Utf8PathBuf::from(".")
        }
        Err(error) => {
            tracing::error!("failed to prepare the proc macro expander working directory: {error}");
            Utf8PathBuf::from(".")
        }
    }
});

fn expander_command(toolchain: &dyn RsToolchainBase, expander_executable: &Path) -> Command {
    let env = IndexMap::from([
        // Let a proc macro know that it is run from intellij-rust
        ("INTELLIJ_RUST".to_owned(), "1".to_owned()),
        ("RA_DONT_COPY_PROC_MACRO_DLL".to_owned(), "1".to_owned()),
        (
            "RUST_ANALYZER_INTERNALS_DO_NOT_USE".to_owned(),
            "this is unstable".to_owned(),
        ),
    ]);
    let executable = match Utf8PathBuf::from_path_buf(expander_executable.to_path_buf()) {
        Ok(executable) => executable,
        Err(executable) => Utf8PathBuf::from(executable.to_string_lossy().into_owned()),
    };
    toolchain.create_general_command_line(
        &executable,
        &WORKING_DIR,
        None,
        BacktraceMode::No,
        &EnvironmentVariablesData::create(env, true),
        &[],
        false,
        true,
    )
}

struct Pool {
    limit: usize,
    supplier: Box<CommandFactory>,
    stack: Mutex<Vec<Option<ProcMacroServerProcess>>>,
    stack_is_not_empty: Condvar,
    is_disposed: AtomicBool,
    _cleaner_shutdown: Sender<()>,
}

/// A process allocated from a [`Pool`]; returned to the pool when dropped.
struct PooledProcess<'a> {
    pool: &'a Pool,
    process: Option<ProcMacroServerProcess>,
}

impl PooledProcess<'_> {
    fn process(&mut self) -> &mut ProcMacroServerProcess {
        self.process
            .as_mut()
            .expect("invariant: the process is present until drop")
    }
}

impl Drop for PooledProcess<'_> {
    fn drop(&mut self) {
        self.pool.free(self.process.take());
    }
}

impl Pool {
    fn new(limit: usize, supplier: Box<CommandFactory>) -> Arc<Pool> {
        let (shutdown, shutdown_receiver) = crossbeam_channel::bounded(0);
        let pool = Arc::new(Pool {
            limit,
            supplier,
            stack: Mutex::new((0..limit).map(|_| None).collect()),
            stack_is_not_empty: Condvar::new(),
            is_disposed: AtomicBool::new(false),
            _cleaner_shutdown: shutdown,
        });
        let weak = Arc::downgrade(&pool);
        let spawned = thread::Builder::new()
            .name("proc-macro-idle-cleaner".to_owned())
            .spawn(move || run_idle_process_cleaner(weak, shutdown_receiver));
        if let Err(error) = spawned {
            tracing::warn!("failed to start the idle proc macro expander cleaner: {error}");
        }
        pool
    }

    fn alloc(&self) -> Result<PooledProcess<'_>, ProcessCreationException> {
        debug_assert!(!self.is_disposed.load(Ordering::Relaxed));
        let value = {
            let mut stack = self.stack.lock();
            while stack.is_empty() {
                await_with_check_cancelled(&self.stack_is_not_empty, &mut stack);
            }
            stack.pop().flatten()
        };
        let mut pooled = PooledProcess {
            pool: self,
            process: None,
        };
        let process = match value {
            Some(process) if process.is_valid() => process,
            invalid => {
                // An invalid process is killed on drop
                drop(invalid);
                self.supply()?
            }
        };
        pooled.process = Some(process);
        Ok(pooled)
    }

    fn supply(&self) -> Result<ProcMacroServerProcess, ProcessCreationException> {
        ProcMacroServerProcess::create_and_run((self.supplier)())
    }

    fn free(&self, process: Option<ProcMacroServerProcess>) {
        let mut stack = self.stack.lock();
        stack.push(process);
        self.stack_is_not_empty.notify_one();
    }

    fn kill_idle_expanders(&self) {
        let processes_to_dispose: Vec<ProcMacroServerProcess> = {
            let mut stack = self.stack.lock();
            stack
                .iter_mut()
                .filter(|it| it.as_ref().is_some_and(|it| it.idle_time() > MAX_IDLE))
                .filter_map(Option::take)
                .collect()
        };
        // Dispose without the lock
        drop(processes_to_dispose);
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.is_disposed.store(true, Ordering::Relaxed);
        let stack = std::mem::take(&mut *self.stack.lock());
        if stack.len() != self.limit {
            tracing::error!(
                "Some processes were not freed! {} != {}",
                stack.len(),
                self.limit
            );
        }
    }
}

fn run_idle_process_cleaner(pool: Weak<Pool>, shutdown: Receiver<()>) {
    loop {
        match shutdown.recv_timeout(MAX_IDLE) {
            Err(RecvTimeoutError::Timeout) => match pool.upgrade() {
                Some(pool) => pool.kill_idle_expanders(),
                None => return,
            },
            Ok(()) | Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[derive(Debug)]
enum ProcessSendError {
    Io(io::Error),
    Timeout,
}

impl From<ProcessSendError> for RequestSendError {
    fn from(error: ProcessSendError) -> RequestSendError {
        match error {
            ProcessSendError::Io(e) => RequestSendError::Io(Arc::new(e)),
            ProcessSendError::Timeout => RequestSendError::Timeout,
        }
    }
}

type Responder = Sender<io::Result<Response>>;

struct ProcessShared {
    child: Mutex<Child>,
    is_disposed: AtomicBool,
}

impl ProcessShared {
    fn dispose(&self) {
        self.is_disposed.store(true, Ordering::Relaxed);
        self.kill_process();
    }

    fn kill_process(&self) {
        let mut child = self.child.lock();
        tracing::debug!("Killing proc macro expander process (pid: {})", child.id());
        let _ = child.kill();
        let _ = child.wait();
    }

    fn is_alive(&self) -> bool {
        matches!(self.child.lock().try_wait(), Ok(None))
    }
}

/// Communicates with a single proc macro expander process and manages its lifecycle. The
/// actual I/O happens on a dedicated thread so that requests can time out.
struct ProcMacroServerProcess {
    shared: Arc<ProcessShared>,
    requests: Sender<(Request, Responder)>,
    last_used: Instant,
    /// Every process starts in the token id span mode.
    span_mode: SpanMode,
}

impl ProcMacroServerProcess {
    #[allow(
        clippy::disallowed_methods,
        reason = "the expander is a long-lived child process talking over piped stdio"
    )]
    fn create_and_run(
        mut command: Command,
    ) -> Result<ProcMacroServerProcess, ProcessCreationException> {
        tracing::debug!(
            "Starting proc macro expander process {:?}",
            command.get_program()
        );
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(ProcessCreationException)?;
        tracing::debug!("Started proc macro expander process (pid: {})", child.id());

        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ProcessCreationException(io::Error::other("no stdio pipes")));
        };
        let shared = Arc::new(ProcessShared {
            child: Mutex::new(child),
            is_disposed: AtomicBool::new(false),
        });
        let (requests, request_receiver) = crossbeam_channel::bounded(0);
        let io_shared = shared.clone();
        let spawned = thread::Builder::new()
            .name("proc-macro-expander-io".to_owned())
            .spawn(move || run_io(&io_shared, &request_receiver, stdin, stdout));
        if let Err(error) = spawned {
            shared.dispose();
            return Err(ProcessCreationException(error));
        }
        Ok(ProcMacroServerProcess {
            shared,
            requests,
            last_used: Instant::now(),
            span_mode: SpanMode::Id,
        })
    }

    fn send(&mut self, request: Request, timeout: Duration) -> Result<Response, ProcessSendError> {
        // Kills the process on any failure, including a cancellation unwind
        struct DisposeGuard<'a>(Option<&'a ProcessShared>);
        impl Drop for DisposeGuard<'_> {
            fn drop(&mut self) {
                if let Some(shared) = self.0 {
                    shared.dispose();
                }
            }
        }

        let mut guard = DisposeGuard(Some(&self.shared));
        let result = self.send_unguarded(request, timeout);
        if result.is_ok() {
            guard.0 = None;
        }
        drop(guard);
        self.last_used = Instant::now();
        result
    }

    fn send_unguarded(
        &self,
        request: Request,
        timeout: Duration,
    ) -> Result<Response, ProcessSendError> {
        if !self.shared.is_alive() {
            return Err(ProcessSendError::Io(io::Error::other(
                "The process has been killed",
            )));
        }
        let (responder, response) = crossbeam_channel::bounded(1);
        let deadline = Instant::now() + timeout;
        match self.requests.send_timeout((request, responder), timeout) {
            Ok(()) => {}
            Err(SendTimeoutError::Timeout(_)) => return Err(ProcessSendError::Timeout),
            Err(SendTimeoutError::Disconnected(_)) => return Err(io_thread_stopped()),
        }
        loop {
            check_canceled_current();
            let now = Instant::now();
            if now >= deadline {
                return Err(ProcessSendError::Timeout);
            }
            match response.recv_timeout((deadline - now).min(CANCELLATION_CHECK_INTERVAL)) {
                Ok(response) => return response.map_err(ProcessSendError::Io),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(io_thread_stopped()),
            }
        }
    }

    fn is_valid(&self) -> bool {
        !self.shared.is_disposed.load(Ordering::Relaxed) && self.shared.is_alive()
    }

    fn idle_time(&self) -> Duration {
        self.last_used.elapsed()
    }
}

fn io_thread_stopped() -> ProcessSendError {
    ProcessSendError::Io(io::Error::other(
        "the proc macro expander I/O thread has stopped",
    ))
}

impl Drop for ProcMacroServerProcess {
    fn drop(&mut self) {
        // The I/O thread stops once the process dies or the request channel is closed
        self.shared.dispose();
    }
}

fn run_io(
    shared: &ProcessShared,
    requests: &Receiver<(Request, Responder)>,
    stdin: ChildStdin,
    stdout: ChildStdout,
) {
    let mut stdin = BufWriter::new(stdin);
    let mut stdout = BufReader::new(stdout);
    while !shared.is_disposed.load(Ordering::Relaxed) {
        let Ok((request, responder)) = requests.recv() else {
            // Normal shutdown
            return;
        };
        match write_and_read(&mut stdin, &mut stdout, &request) {
            Ok(response) => {
                let _ = responder.send(Ok(response));
            }
            Err(error) => {
                let error = try_refine_error(shared, error);
                let _ = responder.send(Err(error));
                break;
            }
        }
    }
    // A very exceptional path. Normally the process is already disposed at this point
    if !shared.is_disposed.load(Ordering::Relaxed) {
        shared.kill_process();
    }
}

/// `EOF` most likely means that the process has exited; tries to wait for its exit code.
fn try_refine_error(shared: &ProcessShared, error: io::Error) -> io::Error {
    let is_eof = matches!(
        error.kind(),
        io::ErrorKind::UnexpectedEof | io::ErrorKind::BrokenPipe
    );
    if !is_eof {
        return error;
    }
    // A longer timeout for tests in order to avoid flaky tests
    let timeout = if is_unit_test_mode() || cfg!(test) {
        Duration::from_millis(2000)
    } else {
        Duration::from_millis(100)
    };
    let deadline = Instant::now() + timeout;
    loop {
        let status = shared.child.lock().try_wait();
        match status {
            Ok(Some(status)) => {
                return ProcessAbortedException::new(error, exit_code(status)).into_io_error();
            }
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            _ => return error,
        }
    }
}

fn exit_code(status: std::process::ExitStatus) -> i32 {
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

fn write_and_read(
    stdin: &mut impl Write,
    stdout: &mut impl BufRead,
    request: &Request,
) -> io::Result<Response> {
    serde_json::to_writer(&mut *stdin, request)?;
    stdin.write_all(b"\n")?;
    stdin.flush()?;

    skip_until_json_object(stdout)?;

    let mut deserializer = serde_json::Deserializer::from_reader(stdout);
    Ok(Response::deserialize(&mut deserializer)?)
}

/// A procedural macro can emit output using `println!()`. Skips it until `{` is found.
fn skip_until_json_object(reader: &mut impl BufRead) -> io::Result<()> {
    loop {
        let buffer = reader.fill_buf()?;
        if buffer.is_empty() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if let Some(position) = buffer.iter().position(|&byte| byte == b'{') {
            reader.consume(position);
            return Ok(());
        }
        let len = buffer.len();
        reader.consume(len);
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn request_is_one_json_line() {
        let mut stdin = Vec::new();
        let mut stdout = Cursor::new(b"{\"ApiVersionCheck\":2}\n".to_vec());
        let response =
            write_and_read(&mut stdin, &mut stdout, &Request::ApiVersionCheck {}).unwrap();
        assert_eq!(response, Response::ApiVersionCheck(2));
        assert_eq!(
            String::from_utf8(stdin).unwrap(),
            "{\"ApiVersionCheck\":{}}\n"
        );
    }

    #[test]
    fn skips_proc_macro_output_and_reads_consecutive_responses() {
        let mut stdin = Vec::new();
        let mut stdout = Cursor::new(
            b"printed by a macro\n{\"ApiVersionCheck\":1}\nmore output {\"ExpandMacro\":{\"Err\":\"boom\"}}\n"
                .to_vec(),
        );
        let request = Request::ApiVersionCheck {};
        assert_eq!(
            write_and_read(&mut stdin, &mut stdout, &request).unwrap(),
            Response::ApiVersionCheck(1)
        );
        assert_eq!(
            write_and_read(&mut stdin, &mut stdout, &request).unwrap(),
            Response::ExpandMacro(Err(super::super::response::PanicMessage {
                message: "boom".to_owned()
            }))
        );
        let error = write_and_read(&mut stdin, &mut stdout, &request).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn truncated_response_is_eof() {
        let mut stdout = Cursor::new(b"{\"ApiVersionCheck\":".to_vec());
        let error =
            write_and_read(&mut Vec::new(), &mut stdout, &Request::ApiVersionCheck {}).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn malformed_response_is_invalid_data() {
        let mut stdout = Cursor::new(b"{\"Unknown\":1}\n".to_vec());
        let error =
            write_and_read(&mut Vec::new(), &mut stdout, &Request::ApiVersionCheck {}).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }
}
