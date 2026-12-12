//! The supervised runner of the extracted test corpus: every test method runs in a worker
//! process on a fresh thread, panics are caught, and a supervisor kills workers exceeding the
//! per-test timeout or memory limit, so a single test can neither stall nor take down a run.
//!
//! Environment:
//! - `ROVER_CORPUS_FILTER`: only run tests whose Kotlin path or class contains this string (or
//!   one of its `|`-separated parts);
//! - `ROVER_CORPUS_REPORT`: append one JSON object per test method to this file;
//! - `ROVER_CORPUS_TIMEOUT`: the per-test timeout in seconds (30 by default), unless a longer
//!   one is registered for the class with [`CorpusRunner::register_timeout`];
//! - `ROVER_CORPUS_JOBS`: the number of worker processes (all cores by default);
//! - `ROVER_CORPUS_MEMORY_MB`: the resident memory limit of a worker (8192 by default).
//!
//! Workers run without `CARGO_TARGET_DIR`, so the Cargo projects of toolchain tests build into
//! their own target directories.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Read, Write};
use std::panic;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

use rover_base::openapiext::set_unit_test_mode;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::hooks::{TestEngineHooks, set_engine_hooks};
use crate::json_runner::{CorpusFile, CorpusRunner, Outcome, corpus_files};
use crate::util::rover_root;

const WORKER_ENV: &str = "ROVER_CORPUS_WORKER";
const RESULT_PREFIX: &str = "\u{1}rover-corpus ";
const READY: &str = "ready";
const MESSAGE_LIMIT: usize = 8000;
const STDERR_TAIL: usize = 16 * 1024;
const TEST_STACK_SIZE: usize = 64 * 1024 * 1024;

/// The outcome of a test method in a report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReportOutcome {
    Pass,
    Fail,
    Panic,
    Timeout,
    Unsupported,
    Ignored,
}

impl ReportOutcome {
    pub const ALL: [ReportOutcome; 6] = [
        ReportOutcome::Pass,
        ReportOutcome::Fail,
        ReportOutcome::Panic,
        ReportOutcome::Timeout,
        ReportOutcome::Unsupported,
        ReportOutcome::Ignored,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ReportOutcome::Pass => "pass",
            ReportOutcome::Fail => "fail",
            ReportOutcome::Panic => "panic",
            ReportOutcome::Timeout => "timeout",
            ReportOutcome::Unsupported => "unsupported",
            ReportOutcome::Ignored => "ignored",
        }
    }

    /// The report outcome of a runner outcome and its message.
    pub fn of(outcome: Outcome) -> (ReportOutcome, String) {
        match outcome {
            Outcome::Passed => (ReportOutcome::Pass, String::new()),
            Outcome::Failed(message) => (ReportOutcome::Fail, message),
            Outcome::Panicked(message) => (ReportOutcome::Panic, message),
            Outcome::Unsupported(message) => (ReportOutcome::Unsupported, message),
            Outcome::NonLiteral => (
                ReportOutcome::Unsupported,
                "the test method is not fully literal".to_owned(),
            ),
            Outcome::Skipped(message) | Outcome::Ignored(message) => {
                (ReportOutcome::Ignored, message)
            }
        }
    }
}

/// One line of a report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportEntry {
    pub kotlin: String,
    pub class: String,
    pub method: String,
    pub outcome: ReportOutcome,
    pub message: String,
}

/// Cuts a message to its first [`MESSAGE_LIMIT`] characters.
pub fn truncate_message(message: &str) -> String {
    match message.char_indices().nth(MESSAGE_LIMIT) {
        Some((index, _)) => message[..index].to_owned(),
        None => message.to_owned(),
    }
}

/// A test method of the corpus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorpusCase {
    pub kotlin: String,
    pub class: String,
    pub method: String,
    /// The base classes of `class`, nearest first.
    pub base_classes: Vec<String>,
    json: PathBuf,
    method_index: usize,
    /// Whether the test uses a project descriptor with the `test-proc-macros` package.
    uses_proc_macros: bool,
}

/// The test methods of all corpus files accepted by `select` (given the Kotlin path) whose
/// Kotlin path or class contains `filter`, or one of its `|`-separated parts.
pub fn corpus_cases(select: impl Fn(&str) -> bool, filter: Option<&str>) -> Vec<CorpusCase> {
    let mut cases = Vec::new();
    for json in corpus_files() {
        let file = CorpusFile::load(&json);
        if !select(&file.file) {
            continue;
        }
        if let Some(filter) = filter
            && !filter
                .split('|')
                .any(|it| file.file.contains(it) || file.class.contains(it))
        {
            continue;
        }
        let uses_proc_macros = |annotations: &[crate::json_runner::Annotation]| {
            annotations.iter().any(|it| {
                it.name == "ProjectDescriptor"
                    && it
                        .args
                        .iter()
                        .any(|arg| arg.symbol_name().is_some_and(|it| it.contains("ProcMacro")))
            })
        };
        let class_uses_proc_macros = uses_proc_macros(&file.class_annotations);
        for (method_index, method) in file.methods.iter().enumerate() {
            cases.push(CorpusCase {
                uses_proc_macros: class_uses_proc_macros || uses_proc_macros(&method.annotations),
                kotlin: file.file.clone(),
                class: file.class.clone(),
                method: method.name.clone(),
                base_classes: file.base_classes.clone(),
                json: json.clone(),
                method_index,
            });
        }
    }
    cases
}

impl CorpusCase {
    /// The class and its base classes, nearest first.
    pub fn class_chain(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.class.as_str()).chain(self.base_classes.iter().map(String::as_str))
    }
}

/// The `mapping_rules.json` rule of the plan applying to a Kotlin file.
#[derive(Debug, Clone, Deserialize)]
struct MappingRule {
    prefix: String,
    action: String,
    #[serde(default)]
    reason: String,
}

#[derive(Debug, Deserialize)]
struct MappingRules {
    rules: Vec<MappingRule>,
}

/// Why a Kotlin test file is not run, from the longest matching `drop`/`defer` rule of the
/// plan: dropped files are ignored by design, deferred ones are unsupported for now.
fn planned_outcome(rules: &[MappingRule], kotlin: &str) -> Option<(ReportOutcome, String)> {
    let rule = rules
        .iter()
        .filter(|rule| kotlin.starts_with(&rule.prefix))
        .max_by_key(|rule| rule.prefix.len())?;
    match rule.action.as_str() {
        "drop" => Some((
            ReportOutcome::Ignored,
            format!("dropped by design: {}", rule.reason),
        )),
        "defer" => Some((
            ReportOutcome::Unsupported,
            format!("deferred: {}", rule.reason),
        )),
        _ => None,
    }
}

fn mapping_rules() -> Vec<MappingRule> {
    let path = rover_root().join("plan/mapping_rules.json");
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<MappingRules>(&text).ok())
        .map(|it| it.rules)
        .unwrap_or_default()
}

/// The last panic of the current thread with its location, recorded by the hook installed by
/// [`install_panic_recorder`].
#[derive(Debug, Clone)]
pub struct RecordedPanic {
    pub message: String,
    pub file: String,
    pub line: u32,
    pub column: u32,
}

impl RecordedPanic {
    /// Whether the panic is a check of the test rather than a crash of the engine: an assertion
    /// of the harness or the tests, a testmark check, or a syntax tree loaded where the test
    /// forbids it (`checkAstNotLoaded`).
    pub fn is_test_failure(&self) -> bool {
        [
            "rover-test-harness",
            "rover-tests",
            "openapiext/testmark.rs",
        ]
        .iter()
        .any(|it| self.file.contains(it))
            || self
                .message
                .starts_with("Access to tree elements not allowed")
    }
}

thread_local! {
    static LAST_PANIC: RefCell<Option<RecordedPanic>> = const { RefCell::new(None) };
}

/// Replaces the default panic hook (which prints every caught panic) with one recording the
/// panic of the thread for [`take_recorded_panic`].
pub fn install_panic_recorder() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        panic::set_hook(Box::new(|info| {
            let message = crate::util::panic_message(info.payload());
            let (file, line, column) = info
                .location()
                .map(|it| (it.file().to_owned(), it.line(), it.column()))
                .unwrap_or_default();
            LAST_PANIC.with(|it| {
                *it.borrow_mut() = Some(RecordedPanic {
                    message,
                    file,
                    line,
                    column,
                })
            });
        }));
    });
}

/// Takes the panic recorded on this thread, if any.
pub fn take_recorded_panic() -> Option<RecordedPanic> {
    LAST_PANIC.with(|it| it.borrow_mut().take())
}

/// The configuration of a corpus run, from the environment.
#[derive(Debug, Clone)]
pub struct CorpusOptions {
    pub filter: Option<String>,
    pub report: Option<PathBuf>,
    pub timeout: Duration,
    pub jobs: usize,
    pub memory_limit_kb: u64,
}

impl CorpusOptions {
    pub fn from_env() -> CorpusOptions {
        let var = |name: &str| std::env::var(name).ok().filter(|it| !it.is_empty());
        let number = |name: &str| var(name).and_then(|it| it.parse::<u64>().ok());
        let filter = var("ROVER_CORPUS_FILTER").or_else(|| {
            std::env::args()
                .skip(1)
                .find(|it| !it.starts_with('-'))
                .filter(|it| !it.is_empty())
        });
        CorpusOptions {
            filter,
            report: var("ROVER_CORPUS_REPORT").map(PathBuf::from),
            timeout: Duration::from_secs(number("ROVER_CORPUS_TIMEOUT").unwrap_or(30)),
            jobs: number("ROVER_CORPUS_JOBS")
                .map(|it| it.max(1) as usize)
                .unwrap_or_else(|| std::thread::available_parallelism().map_or(4, |it| it.get())),
            memory_limit_kb: number("ROVER_CORPUS_MEMORY_MB").unwrap_or(8192) * 1024,
        }
    }
}

/// The entry point of a corpus test binary: runs the corpus files accepted by `select` (given
/// the Kotlin path) against `hooks`. In a worker process, serves the test methods the
/// supervisor sends instead.
pub fn corpus_main(binary: &str, select: fn(&str) -> bool, hooks: Arc<dyn TestEngineHooks>) {
    corpus_main_with(binary, select, hooks, |_| {});
}

/// [`corpus_main`] with the runner extended by `set_up`, e.g. with hand-ported test methods.
pub fn corpus_main_with(
    binary: &str,
    select: fn(&str) -> bool,
    hooks: Arc<dyn TestEngineHooks>,
    set_up: fn(&mut CorpusRunner),
) {
    if std::env::args().any(|it| it == "--list") {
        let options = CorpusOptions::from_env();
        for case in corpus_cases(select, options.filter.as_deref()) {
            println!("{}::{}: test", case.class, case.method);
        }
        return;
    }
    if std::env::var_os(WORKER_ENV).is_some() {
        serve(select, hooks, set_up);
        return;
    }
    let options = CorpusOptions::from_env();
    let mut runner = CorpusRunner::new(hooks);
    set_up(&mut runner);
    let entries = supervise(binary, select, &runner, &options);
    print_summary(binary, &entries);
}

/// The worker side: announces readiness after warming up the shared caches, then runs the case
/// index read from each stdin line and answers with a result line.
fn serve(select: fn(&str) -> bool, hooks: Arc<dyn TestEngineHooks>, set_up: fn(&mut CorpusRunner)) {
    set_unit_test_mode(true);
    install_panic_recorder();
    set_engine_hooks(hooks.clone());
    let filter = CorpusOptions::from_env().filter;
    let cases = corpus_cases(select, filter.as_deref());
    if cases.iter().any(|it| it.uses_proc_macros) {
        let _ = panic::catch_unwind(crate::stdlib_cache::proc_macro_package);
    }
    let _ = panic::catch_unwind(crate::stdlib_cache::prebuilt_stdlib);
    let mut runner = CorpusRunner::new(hooks);
    set_up(&mut runner);
    let runner = Arc::new(runner);
    let mut files: FxHashMap<PathBuf, Arc<CorpusFile>> = FxHashMap::default();
    let stdout = std::io::stdout();
    writeln!(stdout.lock(), "{RESULT_PREFIX}{READY}").ok();
    stdout.lock().flush().ok();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(index) = line.trim().parse::<usize>() else {
            continue;
        };
        let Some(case) = cases.get(index) else {
            continue;
        };
        let file = files
            .entry(case.json.clone())
            .or_insert_with(|| Arc::new(CorpusFile::load(&case.json)))
            .clone();
        let (outcome, message) = run_isolated(&runner, &file, case.method_index);
        let entry = ReportEntry {
            kotlin: case.kotlin.clone(),
            class: case.class.clone(),
            method: case.method.clone(),
            outcome,
            message: truncate_message(&message),
        };
        let json = serde_json::to_string(&entry).expect("invariant: entries serialize");
        let mut out = stdout.lock();
        writeln!(out, "{RESULT_PREFIX}{json}").ok();
        out.flush().ok();
    }
}

/// Runs one test method on a fresh thread, so thread-local state never leaks between tests.
fn run_isolated(
    runner: &Arc<CorpusRunner>,
    file: &Arc<CorpusFile>,
    method_index: usize,
) -> (ReportOutcome, String) {
    let runner = runner.clone();
    let file = file.clone();
    let thread = std::thread::Builder::new()
        .name("corpus-test".to_owned())
        .stack_size(TEST_STACK_SIZE)
        .spawn(move || {
            let method = &file.methods[method_index];
            ReportOutcome::of(runner.run_method(&file, method))
        });
    match thread.map(|it| it.join()) {
        Ok(Ok(result)) => result,
        Ok(Err(payload)) => (
            ReportOutcome::Panic,
            crate::util::panic_message(payload.as_ref()),
        ),
        Err(error) => (
            ReportOutcome::Panic,
            format!("cannot spawn a test thread: {error}"),
        ),
    }
}

enum WorkerMessage {
    Line(String),
    Closed,
}

/// A worker process with the threads draining its output.
struct Worker {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<WorkerMessage>,
    stderr: Arc<Mutex<VecDeque<u8>>>,
}

impl Worker {
    fn spawn(filter: Option<&str>, startup_timeout: Duration) -> Result<Worker, String> {
        let exe = std::env::current_exe().map_err(|error| error.to_string())?;
        let mut command = Command::new(exe);
        command
            .env(WORKER_ENV, "1")
            .env_remove("CARGO_TARGET_DIR")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        match filter {
            Some(filter) => command.env("ROVER_CORPUS_FILTER", filter),
            None => command.env_remove("ROVER_CORPUS_FILTER"),
        };
        let mut child = command
            .spawn()
            .map_err(|error| format!("cannot spawn a worker: {error}"))?;
        let stdin = child.stdin.take().expect("invariant: piped stdin");
        let stdout = child.stdout.take().expect("invariant: piped stdout");
        let mut stderr_pipe = child.stderr.take().expect("invariant: piped stderr");
        let (sender, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Some(message) = line.strip_prefix(RESULT_PREFIX)
                    && sender
                        .send(WorkerMessage::Line(message.to_owned()))
                        .is_err()
                {
                    return;
                }
            }
            let _ = sender.send(WorkerMessage::Closed);
        });
        let stderr = Arc::new(Mutex::new(VecDeque::with_capacity(STDERR_TAIL)));
        let tail = stderr.clone();
        std::thread::spawn(move || {
            let mut buffer = [0u8; 8192];
            while let Ok(read) = stderr_pipe.read(&mut buffer) {
                if read == 0 {
                    break;
                }
                let mut tail = tail.lock().unwrap_or_else(|it| it.into_inner());
                tail.extend(&buffer[..read]);
                let excess = tail.len().saturating_sub(STDERR_TAIL);
                tail.drain(..excess);
            }
        });
        let mut worker = Worker {
            child,
            stdin,
            lines,
            stderr,
        };
        match worker.lines.recv_timeout(startup_timeout) {
            Ok(WorkerMessage::Line(line)) if line == READY => Ok(worker),
            _ => {
                let tail = worker.stderr_tail();
                worker.kill();
                Err(format!("the worker did not start: {tail}"))
            }
        }
    }

    fn stderr_tail(&self) -> String {
        let tail = self.stderr.lock().unwrap_or_else(|it| it.into_inner());
        let bytes: Vec<u8> = tail.iter().copied().collect();
        String::from_utf8_lossy(&bytes).trim().to_owned()
    }

    fn clear_stderr(&self) {
        self.stderr
            .lock()
            .unwrap_or_else(|it| it.into_inner())
            .clear();
    }

    fn resident_kb(&self) -> Option<u64> {
        let status = std::fs::read_to_string(format!("/proc/{}/status", self.child.id())).ok()?;
        let line = status.lines().find(|it| it.starts_with("VmRSS:"))?;
        line.split_whitespace().nth(1)?.parse().ok()
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Runs the case `index` with `timeout`; `Err` means the worker is gone and must be
    /// replaced.
    fn run(
        &mut self,
        index: usize,
        timeout: Duration,
        options: &CorpusOptions,
    ) -> Result<ReportEntry, (ReportOutcome, String)> {
        self.clear_stderr();
        if writeln!(self.stdin, "{index}")
            .and_then(|()| self.stdin.flush())
            .is_err()
        {
            return Err((ReportOutcome::Panic, self.crash_message()));
        }
        let started = Instant::now();
        loop {
            match self.lines.recv_timeout(Duration::from_millis(250)) {
                Ok(WorkerMessage::Line(line)) => {
                    return serde_json::from_str(&line).map_err(|error| {
                        (
                            ReportOutcome::Panic,
                            format!("malformed worker result `{line}`: {error}"),
                        )
                    });
                }
                Ok(WorkerMessage::Closed) | Err(RecvTimeoutError::Disconnected) => {
                    return Err((ReportOutcome::Panic, self.crash_message()));
                }
                Err(RecvTimeoutError::Timeout) => {
                    if started.elapsed() > timeout {
                        self.kill();
                        return Err((
                            ReportOutcome::Timeout,
                            format!("the test exceeded the timeout of {timeout:?}"),
                        ));
                    }
                    if let Some(resident) = self.resident_kb()
                        && resident > options.memory_limit_kb
                    {
                        self.kill();
                        return Err((
                            ReportOutcome::Panic,
                            format!(
                                "the test exceeded the memory limit of {} MB",
                                options.memory_limit_kb / 1024
                            ),
                        ));
                    }
                }
            }
        }
    }

    fn crash_message(&mut self) -> String {
        let status = self
            .child
            .wait()
            .map(|it| it.to_string())
            .unwrap_or_else(|error| error.to_string());
        let tail = self.stderr_tail();
        let tail = tail
            .char_indices()
            .rev()
            .nth(MESSAGE_LIMIT - 200)
            .map_or(tail.as_str(), |(index, _)| &tail[index..]);
        format!("the worker process crashed ({status}): {tail}")
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.kill();
    }
}

/// The supervisor side: runs all cases on `options.jobs` workers and appends the results to
/// the report.
fn supervise(
    binary: &str,
    select: fn(&str) -> bool,
    runner: &CorpusRunner,
    options: &CorpusOptions,
) -> Vec<ReportEntry> {
    let cases = corpus_cases(select, options.filter.as_deref());
    let rules = mapping_rules();
    let report = options.report.as_ref().map(|path| {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap_or_else(|error| panic!("cannot open {}: {error}", path.display()));
        Mutex::new(file)
    });
    let entries = Mutex::new(Vec::with_capacity(cases.len()));
    let record = |entry: ReportEntry| {
        if let Some(report) = &report {
            let line = serde_json::to_string(&entry).expect("invariant: entries serialize");
            let mut file = report.lock().unwrap_or_else(|it| it.into_inner());
            writeln!(file, "{line}").expect("cannot write the report");
        }
        entries
            .lock()
            .unwrap_or_else(|it| it.into_inner())
            .push(entry);
    };
    let mut pending = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        let planned = planned_outcome(&rules, &case.kotlin).filter(|(outcome, _)| {
            *outcome != ReportOutcome::Unsupported || !runner.supports_deferred(&case.kotlin)
        });
        match planned {
            Some((outcome, message)) => record(ReportEntry {
                kotlin: case.kotlin.clone(),
                class: case.class.clone(),
                method: case.method.clone(),
                outcome,
                message: truncate_message(&message),
            }),
            None => pending.push(index),
        }
    }
    if pending.iter().any(|&index| cases[index].uses_proc_macros) {
        // Build the package once before the workers check it concurrently.
        set_unit_test_mode(true);
        if let Err(error) = panic::catch_unwind(crate::stdlib_cache::proc_macro_package) {
            eprintln!(
                "{binary}: cannot build test-proc-macros: {}",
                crate::util::panic_message(error.as_ref())
            );
        }
    }
    eprintln!(
        "{binary}: running {} test methods on {} workers",
        pending.len(),
        options.jobs.min(pending.len())
    );
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let started = Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..options.jobs.min(pending.len()) {
            scope.spawn(|| {
                let mut worker: Option<Worker> = None;
                loop {
                    let position = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&index) = pending.get(position) else {
                        break;
                    };
                    let case = &cases[index];
                    let timeout = case_timeout(runner, case, options);
                    let result = match worker.as_mut() {
                        Some(worker) => worker.run(index, timeout, options),
                        None => {
                            match Worker::spawn(options.filter.as_deref(), Duration::from_secs(900))
                            {
                                Ok(spawned) => worker.insert(spawned).run(index, timeout, options),
                                Err(message) => Err((ReportOutcome::Panic, message)),
                            }
                        }
                    };
                    let entry = result.unwrap_or_else(|(outcome, message)| {
                        worker = None;
                        ReportEntry {
                            kotlin: case.kotlin.clone(),
                            class: case.class.clone(),
                            method: case.method.clone(),
                            outcome,
                            message: truncate_message(&message),
                        }
                    });
                    record(entry);
                    let finished = done.fetch_add(1, Ordering::Relaxed) + 1;
                    if finished.is_multiple_of(500) {
                        eprintln!(
                            "{binary}: {finished}/{} done in {:.0?}",
                            pending.len(),
                            started.elapsed()
                        );
                    }
                }
            });
        }
    });
    entries.into_inner().unwrap_or_else(|it| it.into_inner())
}

/// The timeout of `case`: the one registered for its class if longer than the default.
fn case_timeout(runner: &CorpusRunner, case: &CorpusCase, options: &CorpusOptions) -> Duration {
    runner
        .timeout(case.class_chain())
        .map_or(options.timeout, |timeout| timeout.max(options.timeout))
}

fn print_summary(binary: &str, entries: &[ReportEntry]) {
    let mut counts: BTreeMap<ReportOutcome, usize> = BTreeMap::new();
    for entry in entries {
        *counts.entry(entry.outcome).or_default() += 1;
    }
    let summary: Vec<String> = ReportOutcome::ALL
        .iter()
        .map(|it| format!("{} {}", counts.get(it).copied().unwrap_or(0), it.name()))
        .collect();
    println!(
        "{binary}: {} test methods: {}",
        entries.len(),
        summary.join(", ")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_truncated_on_char_boundaries() {
        let message = "é".repeat(MESSAGE_LIMIT + 1000);
        assert_eq!(truncate_message(&message).chars().count(), MESSAGE_LIMIT);
        assert_eq!(truncate_message("short"), "short");
    }

    #[test]
    fn planned_outcomes_use_the_longest_prefix() {
        let rules = vec![
            MappingRule {
                prefix: "src/test/kotlin/org/rustSlowTests/".to_owned(),
                action: "defer".to_owned(),
                reason: "slow".to_owned(),
            },
            MappingRule {
                prefix: "src/test/kotlin/org/rustSlowTests/console/".to_owned(),
                action: "drop".to_owned(),
                reason: "console".to_owned(),
            },
        ];
        assert_eq!(
            planned_outcome(&rules, "src/test/kotlin/org/rustSlowTests/console/A.kt")
                .map(|it| it.0),
            Some(ReportOutcome::Ignored)
        );
        assert_eq!(
            planned_outcome(&rules, "src/test/kotlin/org/rustSlowTests/B.kt").map(|it| it.0),
            Some(ReportOutcome::Unsupported)
        );
        assert_eq!(
            planned_outcome(&rules, "src/test/kotlin/org/rust/C.kt"),
            None
        );
    }

    #[test]
    fn registered_timeouts_extend_the_default() {
        let mut runner = CorpusRunner::default();
        runner.register_timeout("SlowTestBase", Duration::from_secs(3600));
        runner.register_timeout("ShortTest", Duration::from_secs(1));
        let options = CorpusOptions {
            filter: None,
            report: None,
            timeout: Duration::from_secs(30),
            jobs: 1,
            memory_limit_kb: 0,
        };
        let case = |class: &str, base_classes: &[&str]| CorpusCase {
            kotlin: "a.kt".to_owned(),
            class: class.to_owned(),
            method: "test a".to_owned(),
            base_classes: base_classes.iter().map(|it| (*it).to_owned()).collect(),
            json: PathBuf::new(),
            method_index: 0,
            uses_proc_macros: false,
        };
        let timeout = |case: CorpusCase| case_timeout(&runner, &case, &options).as_secs();
        assert_eq!(
            timeout(case("SlowTest", &["SlowTestBase", "RsTestBase"])),
            3600
        );
        assert_eq!(timeout(case("SlowTestBase", &[])), 3600);
        assert_eq!(timeout(case("OtherTest", &["RsTestBase"])), 30);
        assert_eq!(timeout(case("ShortTest", &[])), 30);
    }

    #[test]
    fn report_entries_serialize_lowercase_outcomes() {
        let entry = ReportEntry {
            kotlin: "a.kt".to_owned(),
            class: "A".to_owned(),
            method: "test a".to_owned(),
            outcome: ReportOutcome::Unsupported,
            message: String::new(),
        };
        let json = serde_json::to_string(&entry).unwrap();
        assert!(json.contains(r#""outcome":"unsupported""#), "{json}");
    }
}
