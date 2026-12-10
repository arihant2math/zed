//! The events of a `cargo nextest run --message-format libtest-json-plus` run: the libtest JSON
//! lines nextest prints on stdout, and the slow test notices of its human readable output on
//! stderr.

use std::sync::LazyLock;

use indexmap::IndexMap;
use regex::Regex;
use rover_base::openapiext::ProcessOutputType;
use rustc_hash::FxHashMap;
use serde::Deserialize;

/// The binary kinds of nextest, the `kind` of the `nextest` object of suite events.
pub const KIND_LIB: &str = "lib";
pub const KIND_PROC_MACRO: &str = "proc-macro";
pub const KIND_TEST: &str = "test";

/// The binary ID nextest gives to the test binary of the target `target_name` of `kind`:
/// the package name for unit tests of libraries, `package::target` for integration tests and
/// `package::kind/target` otherwise.
pub fn binary_id_from_parts(package_name: &str, kind: &str, target_name: &str) -> String {
    match kind {
        KIND_LIB | KIND_PROC_MACRO => package_name.to_owned(),
        KIND_TEST => format!("{package_name}::{target_name}"),
        _ => format!("{package_name}::{kind}/{target_name}"),
    }
}

/// A test of a run: the binary it belongs to and its name within the binary.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NextestTestId {
    /// The nextest binary ID, empty if unknown.
    pub binary_id: String,
    /// The path of the test in its crate, e.g. `tests::parses_header`.
    pub test_name: String,
}

impl NextestTestId {
    /// The package of the test binary.
    pub fn package_name(&self) -> Option<&str> {
        let package = self.binary_id.split("::").next()?;
        (!package.is_empty()).then_some(package)
    }
}

/// A test binary of a run, as described by the `nextest` object of suite events.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NextestBinary {
    pub binary_id: String,
    pub package_name: String,
    /// The crate name for unit tests, the target name otherwise.
    pub binary_name: String,
    pub kind: Option<String>,
}

/// Where a test panicked.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PanicLocation {
    pub file: String,
    pub line: u32,
    pub column: u32,
}

/// Why a test failed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TestFailureKind {
    /// The test panicked, with the panic message and location.
    Panicked {
        message: String,
        location: Option<PanicLocation>,
    },
    /// The test ran longer than the slow timeout allows.
    TimedOut,
    /// The test passed on retry, but flaky tests are configured to fail.
    Flaky,
    /// Another failure, with the message of libtest if any, e.g. for `#[should_panic]` tests
    /// whose panic does not contain the expected string.
    Failed { message: Option<String> },
}

#[derive(Debug, Clone, PartialEq)]
pub enum NextestEvent {
    SuiteStarted {
        binary: NextestBinary,
        test_count: u32,
    },
    SuiteFinished {
        binary: Option<NextestBinary>,
        passed: u32,
        failed: u32,
        ignored: u32,
        filtered_out: u32,
        exec_time: Option<f64>,
    },
    TestStarted {
        test: NextestTestId,
    },
    TestPassed {
        test: NextestTestId,
        exec_time: Option<f64>,
        /// The number of attempts, when the test was retried.
        attempts: Option<u32>,
    },
    TestFailed {
        test: NextestTestId,
        exec_time: Option<f64>,
        attempts: Option<u32>,
        kind: TestFailureKind,
        /// The combined stdout and stderr of the test.
        output: String,
    },
    TestIgnored {
        test: NextestTestId,
        message: Option<String>,
    },
    /// The test is still running after its slow timeout.
    TestSlow {
        test: NextestTestId,
        /// The time the test has been running for, e.g. `> 60.000s`.
        elapsed: String,
    },
    /// A line of stdout that is not a test event.
    Stdout(String),
    /// A line of stderr that is not a test event: build output and the nextest progress.
    Stderr(String),
}

#[derive(Debug, Deserialize)]
struct LibtestMessage {
    #[serde(rename = "type")]
    type_: String,
    event: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    test_count: Option<u32>,
    #[serde(default)]
    passed: Option<u32>,
    #[serde(default)]
    failed: Option<u32>,
    #[serde(default)]
    ignored: Option<u32>,
    #[serde(default)]
    filtered_out: Option<u32>,
    #[serde(default)]
    exec_time: Option<f64>,
    #[serde(default)]
    stdout: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    nextest: Option<NextestObject>,
}

#[derive(Debug, Deserialize)]
struct NextestObject {
    #[serde(rename = "crate")]
    crate_: String,
    test_binary: String,
    kind: String,
}

/// A test name of the libtest output of nextest, `package::binary[@stress-N]$test[#attempts]`.
struct LibtestName<'a> {
    package_name: &'a str,
    binary_name: &'a str,
    test_name: &'a str,
    attempts: Option<u32>,
}

impl LibtestName<'_> {
    fn parse(name: &str) -> Option<LibtestName<'_>> {
        let (binary, test) = name.split_once('$')?;
        let binary = binary
            .split_once("@stress-")
            .map_or(binary, |(binary, _)| binary);
        let (package_name, binary_name) = binary.split_once("::")?;
        // Test names only contain `#` in raw identifiers, never followed by digits only.
        let (test_name, attempts) = match test.rsplit_once('#') {
            Some((test_name, attempts))
                if !attempts.is_empty() && attempts.bytes().all(|it| it.is_ascii_digit()) =>
            {
                (test_name, attempts.parse().ok())
            }
            _ => (test, None),
        };
        Some(LibtestName {
            package_name,
            binary_name,
            test_name,
            attempts,
        })
    }
}

/// Turns the output of a nextest run into [`NextestEvent`]s, line by line.
#[derive(Debug, Default)]
pub struct NextestEventsParser {
    /// The kinds of the binaries of the run by package and binary name, from the suite events.
    kinds: FxHashMap<(String, String), String>,
}

impl NextestEventsParser {
    pub fn new() -> NextestEventsParser {
        NextestEventsParser::default()
    }

    /// Parses a line of the output, without its line terminator.
    pub fn process_line(&mut self, line: &str, output_type: ProcessOutputType) -> NextestEvent {
        let line = line.trim_end_matches(['\r', '\n']);
        match output_type {
            ProcessOutputType::Stdout => self
                .libtest_event(line)
                .unwrap_or_else(|| NextestEvent::Stdout(line.to_owned())),
            ProcessOutputType::Stderr => {
                slow_test_event(line).unwrap_or_else(|| NextestEvent::Stderr(line.to_owned()))
            }
        }
    }

    /// Parses the whole output of a stream.
    pub fn process_text(
        &mut self,
        text: &str,
        output_type: ProcessOutputType,
    ) -> Vec<NextestEvent> {
        text.lines()
            .map(|line| self.process_line(line, output_type))
            .collect()
    }

    fn libtest_event(&mut self, line: &str) -> Option<NextestEvent> {
        if !line.starts_with('{') {
            return None;
        }
        let message: LibtestMessage = serde_json::from_str(line).ok()?;
        let binary = message.nextest.as_ref().map(|nextest| {
            self.kinds.insert(
                (nextest.crate_.clone(), nextest.test_binary.clone()),
                nextest.kind.clone(),
            );
            NextestBinary {
                binary_id: binary_id_from_parts(
                    &nextest.crate_,
                    &nextest.kind,
                    &nextest.test_binary,
                ),
                package_name: nextest.crate_.clone(),
                binary_name: nextest.test_binary.clone(),
                kind: Some(nextest.kind.clone()),
            }
        });
        match (message.type_.as_str(), message.event.as_str()) {
            ("suite", "started") => Some(NextestEvent::SuiteStarted {
                binary: binary?,
                test_count: message.test_count.unwrap_or(0),
            }),
            ("suite", "ok" | "failed") => Some(NextestEvent::SuiteFinished {
                binary,
                passed: message.passed.unwrap_or(0),
                failed: message.failed.unwrap_or(0),
                ignored: message.ignored.unwrap_or(0),
                filtered_out: message.filtered_out.unwrap_or(0),
                exec_time: message.exec_time,
            }),
            ("test", event) => {
                let name = LibtestName::parse(message.name.as_deref()?)?;
                let test = self.test_id(&name);
                match event {
                    "started" => Some(NextestEvent::TestStarted { test }),
                    "ok" => Some(NextestEvent::TestPassed {
                        test,
                        exec_time: message.exec_time,
                        attempts: name.attempts,
                    }),
                    "failed" => {
                        let output = message.stdout.unwrap_or_default();
                        let kind = failure_kind(
                            message.reason.as_deref(),
                            message.message.as_deref(),
                            &output,
                        );
                        Some(NextestEvent::TestFailed {
                            test,
                            exec_time: message.exec_time,
                            attempts: name.attempts,
                            kind,
                            output,
                        })
                    }
                    "ignored" => Some(NextestEvent::TestIgnored {
                        test,
                        message: message.message,
                    }),
                    "timeout" => Some(NextestEvent::TestSlow {
                        test,
                        elapsed: String::new(),
                    }),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn test_id(&self, name: &LibtestName<'_>) -> NextestTestId {
        let kind = self
            .kinds
            .get(&(name.package_name.to_owned(), name.binary_name.to_owned()))
            .map(String::as_str);
        // Without the `nextest` objects of `libtest-json-plus`, a binary named after the crate
        // of its package is taken for the unit tests of the library.
        let kind = kind.unwrap_or(if name.binary_name == name.package_name.replace('-', "_") {
            KIND_LIB
        } else {
            KIND_TEST
        });
        NextestTestId {
            binary_id: binary_id_from_parts(name.package_name, kind, name.binary_name),
            test_name: name.test_name.to_owned(),
        }
    }
}

fn failure_kind(reason: Option<&str>, message: Option<&str>, output: &str) -> TestFailureKind {
    match reason {
        Some("time limit exceeded") => return TestFailureKind::TimedOut,
        Some("flaky test treated as failure") => return TestFailureKind::Flaky,
        _ => {}
    }
    if let Some(message) = message {
        return TestFailureKind::Failed {
            message: Some(message.to_owned()),
        };
    }
    match parse_panic(output) {
        Some((message, location)) => TestFailureKind::Panicked { message, location },
        None => TestFailureKind::Failed { message: None },
    }
}

static PANIC_HEADER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^thread '[^']*'(?: \(\d+\))? panicked at (.*)$").unwrap());

static LEGACY_PANIC_LOCATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)', ([^\n]+):(\d+):(\d+)$").unwrap());

/// The message and location of the first panic in `output`, in the format of Rust 1.73+
/// (`panicked at src/lib.rs:1:5:` followed by the message) or the earlier one
/// (`panicked at 'message', src/lib.rs:1:5`).
pub fn parse_panic(output: &str) -> Option<(String, Option<PanicLocation>)> {
    let header = PANIC_HEADER.captures(output)?;
    let rest = header.get(1)?;
    let after = &output[rest.start()..];
    if let Some(legacy) = after.strip_prefix('\'') {
        let Some(location) = LEGACY_PANIC_LOCATION.captures(legacy) else {
            return Some((legacy.lines().next().unwrap_or_default().to_owned(), None));
        };
        let message = legacy[..location.get(0)?.start()].to_owned();
        return Some((
            message,
            location_from_parts(&location[1], &location[2], &location[3]),
        ));
    }
    let location = rest.as_str().trim_end();
    let location = location.strip_suffix(':').unwrap_or(location);
    let location = parse_location(location);
    let message = output[rest.end()..]
        .lines()
        .skip(1)
        .take_while(|line| {
            !line.starts_with("note: run with `RUST_BACKTRACE")
                && !line.starts_with("stack backtrace:")
                && !PANIC_HEADER.is_match(line)
        })
        .collect::<Vec<_>>()
        .join("\n");
    Some((message.trim_end().to_owned(), location))
}

fn parse_location(location: &str) -> Option<PanicLocation> {
    let mut parts = location.rsplitn(3, ':');
    let column = parts.next()?;
    let line = parts.next()?;
    let file = parts.next()?;
    location_from_parts(file, line, column)
}

fn location_from_parts(file: &str, line: &str, column: &str) -> Option<PanicLocation> {
    Some(PanicLocation {
        file: file.to_owned(),
        line: line.parse().ok()?,
        column: column.parse().ok()?,
    })
}

static ANSI_ESCAPE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]").unwrap());

/// A `SLOW [> 60.000s] (counter) binary-id test_name` line, possibly prefixed with `TRY n`.
static SLOW_TEST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:TRY \d+ )?SLOW \[([^\]]*)\](?: \([^)]*\))? (\S+) (\S+)\s*$").unwrap()
});

fn slow_test_event(line: &str) -> Option<NextestEvent> {
    let line = ANSI_ESCAPE.replace_all(line, "");
    let captures = SLOW_TEST.captures(&line)?;
    Some(NextestEvent::TestSlow {
        test: NextestTestId {
            binary_id: captures[2].to_owned(),
            test_name: captures[3].to_owned(),
        },
        elapsed: captures[1].trim().to_owned(),
    })
}

/// The outcome of a test in a run.
#[derive(Debug, Clone, PartialEq)]
pub enum TestOutcome {
    Running,
    Passed,
    Failed(TestFailureKind),
    Ignored,
}

/// The outcomes of the tests of a run, in the order they started.
#[derive(Debug, Clone, Default)]
pub struct NextestRunSummary {
    outcomes: IndexMap<NextestTestId, TestOutcome>,
    slow: Vec<NextestTestId>,
}

impl NextestRunSummary {
    pub fn new() -> NextestRunSummary {
        NextestRunSummary::default()
    }

    /// The summary of the stdout of a whole run.
    pub fn from_output(stdout: &str) -> NextestRunSummary {
        let mut parser = NextestEventsParser::new();
        let mut summary = NextestRunSummary::new();
        for event in parser.process_text(stdout, ProcessOutputType::Stdout) {
            summary.record(&event);
        }
        summary
    }

    pub fn record(&mut self, event: &NextestEvent) {
        let (test, outcome) = match event {
            NextestEvent::TestStarted { test } => {
                self.outcomes
                    .entry(test.clone())
                    .or_insert(TestOutcome::Running);
                return;
            }
            NextestEvent::TestPassed { test, .. } => (test, TestOutcome::Passed),
            NextestEvent::TestFailed { test, kind, .. } => {
                (test, TestOutcome::Failed(kind.clone()))
            }
            NextestEvent::TestIgnored { test, .. } => (test, TestOutcome::Ignored),
            NextestEvent::TestSlow { test, .. } => {
                if !self.slow.contains(test) {
                    self.slow.push(test.clone());
                }
                return;
            }
            _ => return,
        };
        self.outcomes.insert(test.clone(), outcome);
    }

    pub fn outcome(&self, test: &NextestTestId) -> Option<&TestOutcome> {
        self.outcomes.get(test)
    }

    pub fn failed_tests(&self) -> impl Iterator<Item = &NextestTestId> {
        self.tests_with(|outcome| matches!(outcome, TestOutcome::Failed(_)))
    }

    pub fn passed_tests(&self) -> impl Iterator<Item = &NextestTestId> {
        self.tests_with(|outcome| *outcome == TestOutcome::Passed)
    }

    pub fn ignored_tests(&self) -> impl Iterator<Item = &NextestTestId> {
        self.tests_with(|outcome| *outcome == TestOutcome::Ignored)
    }

    /// The tests reported as slow, by the slow notices of the stderr of the run.
    pub fn slow_tests(&self) -> &[NextestTestId] {
        &self.slow
    }

    fn tests_with(
        &self,
        predicate: impl Fn(&TestOutcome) -> bool,
    ) -> impl Iterator<Item = &NextestTestId> {
        self.outcomes
            .iter()
            .filter(move |(_, outcome)| predicate(outcome))
            .map(|(test, _)| test)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(binary_id: &str, test_name: &str) -> NextestTestId {
        NextestTestId {
            binary_id: binary_id.to_owned(),
            test_name: test_name.to_owned(),
        }
    }

    fn stdout(parser: &mut NextestEventsParser, line: &str) -> NextestEvent {
        parser.process_line(line, ProcessOutputType::Stdout)
    }

    #[test]
    fn computes_binary_ids() {
        assert_eq!(
            binary_id_from_parts("http-core", "lib", "http_core"),
            "http-core"
        );
        assert_eq!(
            binary_id_from_parts("derive", "proc-macro", "derive"),
            "derive"
        );
        assert_eq!(binary_id_from_parts("http", "test", "api"), "http::api");
        assert_eq!(
            binary_id_from_parts("http", "bin", "server"),
            "http::bin/server"
        );
        assert_eq!(
            binary_id_from_parts("http", "example", "x"),
            "http::example/x"
        );
    }

    #[test]
    fn parses_suite_events() {
        let mut parser = NextestEventsParser::new();
        let binary = NextestBinary {
            binary_id: "http::bin/server".to_owned(),
            package_name: "http".to_owned(),
            binary_name: "server".to_owned(),
            kind: Some("bin".to_owned()),
        };
        assert_eq!(
            stdout(
                &mut parser,
                r#"{"type":"suite","event":"started","test_count":3,"nextest":{"crate":"http","test_binary":"server","kind":"bin"}}"#
            ),
            NextestEvent::SuiteStarted {
                binary: binary.clone(),
                test_count: 3
            }
        );
        assert_eq!(
            stdout(
                &mut parser,
                r#"{"type":"test","event":"started","name":"http::server$tests::serves"}"#
            ),
            NextestEvent::TestStarted {
                test: id("http::bin/server", "tests::serves")
            }
        );
        assert_eq!(
            stdout(
                &mut parser,
                r#"{"type":"suite","event":"failed","passed":1,"failed":1,"ignored":1,"measured":0,"filtered_out":2,"exec_time":0.5,"nextest":{"crate":"http","test_binary":"server","kind":"bin"}}"#
            ),
            NextestEvent::SuiteFinished {
                binary: Some(binary),
                passed: 1,
                failed: 1,
                ignored: 1,
                filtered_out: 2,
                exec_time: Some(0.5),
            }
        );
    }

    #[test]
    fn parses_passed_ignored_and_retried_tests() {
        let mut parser = NextestEventsParser::new();
        stdout(
            &mut parser,
            r#"{"type":"suite","event":"started","test_count":2,"nextest":{"crate":"http-core","test_binary":"http_core","kind":"lib"}}"#,
        );
        assert_eq!(
            stdout(
                &mut parser,
                r#"{"type":"test","event":"ok","name":"http-core::http_core$tests::parses_header","exec_time":0.012}"#
            ),
            NextestEvent::TestPassed {
                test: id("http-core", "tests::parses_header"),
                exec_time: Some(0.012),
                attempts: None,
            }
        );
        assert_eq!(
            stdout(
                &mut parser,
                r#"{"type":"test","event":"ok","name":"http-core::http_core$tests::r#flaky#3","exec_time":1.0}"#
            ),
            NextestEvent::TestPassed {
                test: id("http-core", "tests::r#flaky"),
                exec_time: Some(1.0),
                attempts: Some(3),
            }
        );
        assert_eq!(
            stdout(
                &mut parser,
                r#"{"type":"test","event":"ignored","name":"http-core::http_core$tests::slow"}"#
            ),
            NextestEvent::TestIgnored {
                test: id("http-core", "tests::slow"),
                message: None,
            }
        );
        assert_eq!(
            stdout(
                &mut parser,
                r#"{"type":"test","event":"started","name":"http-core::http_core@stress-2$tests::a"}"#
            ),
            NextestEvent::TestStarted {
                test: id("http-core", "tests::a")
            }
        );
    }

    #[test]
    fn guesses_binaries_without_nextest_objects() {
        let mut parser = NextestEventsParser::new();
        assert_eq!(
            stdout(
                &mut parser,
                r#"{"type":"test","event":"started","name":"my-crate::my_crate$a"}"#
            ),
            NextestEvent::TestStarted {
                test: id("my-crate", "a")
            }
        );
        assert_eq!(
            stdout(
                &mut parser,
                r#"{"type":"test","event":"started","name":"my-crate::api$b"}"#
            ),
            NextestEvent::TestStarted {
                test: id("my-crate::api", "b")
            }
        );
    }

    #[test]
    fn parses_panicked_tests() {
        let mut parser = NextestEventsParser::new();
        let line = r#"{"type":"test","event":"failed","name":"http::http$tests::parses_header","exec_time":0.003,"stdout":"some output\nthread 'tests::parses_header' panicked at src/lib.rs:10:9:\nassertion `left == right` failed\n  left: 1\n right: 2\nnote: run with `RUST_BACKTRACE=1` environment variable to display a backtrace\n"}"#;
        let NextestEvent::TestFailed {
            test,
            kind,
            output,
            exec_time,
            ..
        } = stdout(&mut parser, line)
        else {
            panic!("not a failure");
        };
        assert_eq!(test, id("http", "tests::parses_header"));
        assert_eq!(exec_time, Some(0.003));
        assert!(output.starts_with("some output\n"));
        assert_eq!(
            kind,
            TestFailureKind::Panicked {
                message: "assertion `left == right` failed\n  left: 1\n right: 2".to_owned(),
                location: Some(PanicLocation {
                    file: "src/lib.rs".to_owned(),
                    line: 10,
                    column: 9,
                }),
            }
        );
    }

    #[test]
    fn parses_panics_of_all_rust_versions() {
        assert_eq!(
            parse_panic("thread 'main' (4242) panicked at src\\main.rs:3:5:\nboom\n"),
            Some((
                "boom".to_owned(),
                Some(PanicLocation {
                    file: "src\\main.rs".to_owned(),
                    line: 3,
                    column: 5,
                })
            ))
        );
        assert_eq!(
            parse_panic(
                "thread 'tests::a' panicked at 'assertion failed: `(left == right)`\n  left: `1`,\n right: `2`', src/lib.rs:4:5\nnote: run with `RUST_BACKTRACE=1`\n"
            ),
            Some((
                "assertion failed: `(left == right)`\n  left: `1`,\n right: `2`".to_owned(),
                Some(PanicLocation {
                    file: "src/lib.rs".to_owned(),
                    line: 4,
                    column: 5,
                })
            ))
        );
        assert_eq!(parse_panic("Error: \"failed\"\n"), None);
    }

    #[test]
    fn parses_other_failures() {
        let mut parser = NextestEventsParser::new();
        let failure = |parser: &mut NextestEventsParser, line: &str| match stdout(parser, line) {
            NextestEvent::TestFailed { kind, .. } => kind,
            event => panic!("not a failure: {event:?}"),
        };
        assert_eq!(
            failure(
                &mut parser,
                r#"{"type":"test","event":"failed","name":"a::a$t","exec_time":60.0,"reason":"time limit exceeded"}"#
            ),
            TestFailureKind::TimedOut
        );
        assert_eq!(
            failure(
                &mut parser,
                r#"{"type":"test","event":"failed","name":"a::a$t#2","exec_time":1.0,"reason":"flaky test treated as failure"}"#
            ),
            TestFailureKind::Flaky
        );
        assert_eq!(
            failure(
                &mut parser,
                r#"{"type":"test","event":"failed","name":"a::a$t","exec_time":1.0,"stdout":"Error: \"bad\"\n"}"#
            ),
            TestFailureKind::Failed { message: None }
        );
        assert_eq!(
            failure(
                &mut parser,
                r#"{"type":"test","event":"failed","name":"a::a$t","stdout":"thread 't' panicked at src/lib.rs:1:1:\nother\n","message":"panic did not contain expected string\n      panic message: `\"other\"`,\n expected substring: `\"boom\"`"}"#
            ),
            TestFailureKind::Failed {
                message: Some("panic did not contain expected string\n      panic message: `\"other\"`,\n expected substring: `\"boom\"`".to_owned())
            }
        );
    }

    #[test]
    fn parses_slow_tests_and_plain_output() {
        let mut parser = NextestEventsParser::new();
        assert_eq!(
            parser.process_line(
                "        \u{1b}[33mSLOW\u{1b}[0m [> 60.000s] ( 3/10) http::api tests::waits",
                ProcessOutputType::Stderr
            ),
            NextestEvent::TestSlow {
                test: id("http::api", "tests::waits"),
                elapsed: "> 60.000s".to_owned(),
            }
        );
        assert_eq!(
            parser.process_line(
                "  TRY 2 SLOW [>120.000s] http tests::waits",
                ProcessOutputType::Stderr
            ),
            NextestEvent::TestSlow {
                test: id("http", "tests::waits"),
                elapsed: ">120.000s".to_owned(),
            }
        );
        assert_eq!(
            stdout(
                &mut parser,
                r#"{"type":"test","event":"timeout","name":"http::http$tests::waits"}"#
            ),
            NextestEvent::TestSlow {
                test: id("http", "tests::waits"),
                elapsed: String::new(),
            }
        );
        assert_eq!(
            parser.process_line("   Compiling http v0.1.0", ProcessOutputType::Stderr),
            NextestEvent::Stderr("   Compiling http v0.1.0".to_owned())
        );
        assert_eq!(
            stdout(&mut parser, "hello\r"),
            NextestEvent::Stdout("hello".to_owned())
        );
        assert_eq!(
            stdout(&mut parser, "{not json"),
            NextestEvent::Stdout("{not json".to_owned())
        );
    }

    #[test]
    fn summarizes_runs() {
        let output = [
            r#"{"type":"suite","event":"started","test_count":4,"nextest":{"crate":"http","test_binary":"http","kind":"lib"}}"#,
            r#"{"type":"test","event":"started","name":"http::http$a"}"#,
            r#"{"type":"test","event":"started","name":"http::http$b"}"#,
            r#"{"type":"test","event":"started","name":"http::http$c"}"#,
            r#"{"type":"test","event":"started","name":"http::http$d"}"#,
            r#"{"type":"test","event":"ok","name":"http::http$a","exec_time":0.1}"#,
            r#"{"type":"test","event":"failed","name":"http::http$b","exec_time":0.1,"stdout":"thread 'b' panicked at src/lib.rs:1:1:\nx\n"}"#,
            r#"{"type":"test","event":"failed","name":"http::http$d#2","exec_time":0.1,"stdout":""}"#,
            r#"{"type":"test","event":"ignored","name":"http::http$c"}"#,
            r#"{"type":"suite","event":"failed","passed":1,"failed":2,"ignored":1,"measured":0,"filtered_out":0,"exec_time":0.3,"nextest":{"crate":"http","test_binary":"http","kind":"lib"}}"#,
        ]
        .join("\n");
        let summary = NextestRunSummary::from_output(&output);
        assert_eq!(
            summary.passed_tests().collect::<Vec<_>>(),
            [&id("http", "a")]
        );
        assert_eq!(
            summary.failed_tests().collect::<Vec<_>>(),
            [&id("http", "b"), &id("http", "d")]
        );
        assert_eq!(
            summary.ignored_tests().collect::<Vec<_>>(),
            [&id("http", "c")]
        );
        assert_eq!(id("http::api", "x").package_name(), Some("http"));
        assert_eq!(id("", "x").package_name(), None);
    }
}
