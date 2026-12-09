//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/test/CargoTestEventsConverter.kt

use std::fmt;
use std::sync::LazyLock;
use std::time::Instant;

use indexmap::{IndexMap, IndexSet};
use regex::Regex;
use rover_base::openapiext::ProcessOutputType;
use rover_cargo::project::workspace::Target;
use rover_db::RoverDb;
use rustc_hash::{FxHashMap, FxHashSet};
use semver::Version;
use serde::Deserialize;
use serde_json::{Map, Value};

type NodeId = String;

/// A test event, IntelliJ's `ServiceMessageBuilder`: a TeamCity service message with its
/// attributes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceMessageBuilder {
    pub name: String,
    pub attributes: IndexMap<String, String>,
}

impl ServiceMessageBuilder {
    pub fn new(name: impl Into<String>) -> ServiceMessageBuilder {
        ServiceMessageBuilder {
            name: name.into(),
            attributes: IndexMap::new(),
        }
    }

    pub fn test_suite_started(name: &str) -> ServiceMessageBuilder {
        ServiceMessageBuilder::new("testSuiteStarted").add_attribute("name", name)
    }

    pub fn test_suite_finished(name: &str) -> ServiceMessageBuilder {
        ServiceMessageBuilder::new("testSuiteFinished").add_attribute("name", name)
    }

    pub fn test_started(name: &str) -> ServiceMessageBuilder {
        ServiceMessageBuilder::new("testStarted").add_attribute("name", name)
    }

    pub fn test_finished(name: &str) -> ServiceMessageBuilder {
        ServiceMessageBuilder::new("testFinished").add_attribute("name", name)
    }

    pub fn test_failed(name: &str) -> ServiceMessageBuilder {
        ServiceMessageBuilder::new("testFailed").add_attribute("name", name)
    }

    pub fn test_ignored(name: &str) -> ServiceMessageBuilder {
        ServiceMessageBuilder::new("testIgnored").add_attribute("name", name)
    }

    pub fn test_std_out(name: &str) -> ServiceMessageBuilder {
        ServiceMessageBuilder::new("testStdOut").add_attribute("name", name)
    }

    pub fn add_attribute(
        mut self,
        name: impl Into<String>,
        value: impl Into<String>,
    ) -> ServiceMessageBuilder {
        self.attributes.insert(name.into(), value.into());
        self
    }
}

impl fmt::Display for ServiceMessageBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "##teamcity[{}", self.name)?;
        for (name, value) in &self.attributes {
            write!(f, " {name}='")?;
            for c in value.chars() {
                match c {
                    '|' => f.write_str("||")?,
                    '\'' => f.write_str("|'")?,
                    '\n' => f.write_str("|n")?,
                    '\r' => f.write_str("|r")?,
                    '[' => f.write_str("|[")?,
                    ']' => f.write_str("|]")?,
                    '\u{0085}' => f.write_str("|x")?,
                    '\u{2028}' => f.write_str("|l")?,
                    '\u{2029}' => f.write_str("|p")?,
                    _ => write!(f, "{c}")?,
                }
            }
            f.write_str("'")?;
        }
        f.write_str("]")
    }
}

/// Receives the test events of a converter, IntelliJ's `ServiceMessageVisitor` together with
/// the `GeneralTestEventsProcessor` of `OutputToGeneralTestEventsConverter`.
pub trait ServiceMessageVisitor {
    fn on_tests_reporter_attached(&mut self);

    fn visit_service_message(&mut self, message: &ServiceMessageBuilder, output_type: ProcessOutputType);
}

/// Converts the JSON output of libtest (`--format json`) into test events.
#[derive(Debug)]
pub struct CargoTestEventsConverter {
    test_framework_name: String,
    rustc_version: Option<Version>,
    converter_state: State,
    suites_stack: Vec<NodeId>,
    suites_to_not_finished_children: FxHashMap<NodeId, FxHashSet<NodeId>>,
    tests_start_times: FxHashMap<NodeId, Instant>,
    pending_finished_suites: IndexSet<NodeId>,
    doctest_package_counter: u32,
}

static RUSTC_1_73_BETA: LazyLock<Version> =
    LazyLock::new(|| Version::parse("1.73.0-beta").expect("invariant: valid version"));

static NAME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#""name":\s*"(?<name>[^"]+)""#).expect("invariant: valid regex")
});

static LINE_NUMBER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\s+\(line\s+(?<line>\d+)\)\s*").expect("invariant: valid regex")
});

static ERROR_MESSAGE_RE_OLD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?ms)thread '.*' panicked at '(?<fullMessage>(assertion failed: `\(left (?<sign>.*) right\)`\s*left: `(?<left>.*?)`,\s*right: `(?<right>.*?)`(: )?)?(?<message>.*))',",
    )
    .expect("invariant: valid regex")
});

static ERROR_MESSAGE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?ms)thread '.*' panicked at (\S*)\n(?<fullMessage>(assertion `left (?<sign>.*) right` failed(: )?)?(?<message>.*?)\n\s*(left: (?<left>.*?)\n\s*right: (?<right>.*?)\n)?)(note|stack backtrace):",
    )
    .expect("invariant: valid regex")
});

impl CargoTestEventsConverter {
    const TARGET_PATH_PART: &'static str = "/target/";
    const ROOT_SUITE: &'static str = "0";
    const NAME_SEPARATOR: &'static str = "::";
    const DOCTESTS_SUFFIX: &'static str = "doctests";

    pub fn new(
        test_framework_name: impl Into<String>,
        rustc_version: Option<Version>,
    ) -> CargoTestEventsConverter {
        CargoTestEventsConverter {
            test_framework_name: test_framework_name.into(),
            rustc_version,
            converter_state: State::StartMessage,
            suites_stack: Vec::new(),
            suites_to_not_finished_children: FxHashMap::default(),
            tests_start_times: FxHashMap::default(),
            pending_finished_suites: IndexSet::new(),
            doctest_package_counter: 0,
        }
    }

    pub fn test_framework_name(&self) -> &str {
        &self.test_framework_name
    }

    fn target(&self) -> &str {
        self.suites_stack
            .first()
            .map_or(Self::ROOT_SUITE, String::as_str)
    }

    fn current_suite(&self) -> &str {
        self.suites_stack
            .last()
            .map_or(Self::ROOT_SUITE, String::as_str)
    }

    /// Handles a line of the test process output. Returns `false` if the line is not a libtest
    /// JSON message and must be printed as is.
    pub fn process_service_messages(
        &mut self,
        db: &RoverDb,
        text: &str,
        output_type: ProcessOutputType,
        visitor: &mut dyn ServiceMessageVisitor,
    ) -> bool {
        todo!()
    }

    fn handle_start_message(&mut self, db: &RoverDb, text: &str) {
        todo!()
    }

    fn handle_test_message(
        &mut self,
        json_object: &Map<String, Value>,
        output_type: ProcessOutputType,
        visitor: &mut dyn ServiceMessageVisitor,
    ) -> bool {
        todo!()
    }

    fn handle_suite_message(
        &mut self,
        json_object: &Map<String, Value>,
        output_type: ProcessOutputType,
        visitor: &mut dyn ServiceMessageVisitor,
    ) -> bool {
        todo!()
    }

    fn create_service_messages_for_libtest_test_message(
        &mut self,
        test_message: &LibtestTestMessage,
    ) -> Option<Vec<ServiceMessageBuilder>> {
        todo!()
    }

    fn create_service_messages_for_libtest_bench_message(
        &mut self,
        bench_message: &LibtestBenchMessage,
    ) -> Vec<ServiceMessageBuilder> {
        todo!()
    }

    fn create_service_messages_for_libtest_suite_message(
        &mut self,
        suite_message: &LibtestSuiteMessage,
        visitor: &mut dyn ServiceMessageVisitor,
    ) -> Option<Vec<ServiceMessageBuilder>> {
        todo!()
    }

    fn record_test_start_time(&mut self, test: &str) {
        self.tests_start_times.insert(test.to_owned(), Instant::now());
    }

    fn record_suite_child_started(&mut self, node: &str) {
        self.suites_to_not_finished_children
            .entry(node.parent().to_owned())
            .or_default()
            .insert(node.to_owned());
    }

    fn record_suite_child_finished(&mut self, node: &str) {
        if let Some(children) = self.suites_to_not_finished_children.get_mut(node.parent()) {
            children.remove(node);
        }
    }

    /// The test duration in milliseconds. It can't really be measured this way, it should be
    /// implemented on the libtest side, but for now this is an acceptable solution.
    fn get_test_duration(&self, test: &str) -> String {
        todo!()
    }

    fn process_finished_suites(&mut self, messages: &mut Vec<ServiceMessageBuilder>) {
        todo!()
    }

    fn get_not_finished_children(&self, suite: &str) -> FxHashSet<NodeId> {
        self.suites_to_not_finished_children
            .get(suite)
            .cloned()
            .unwrap_or_default()
    }

    fn recursively_init_containing_suite(
        &mut self,
        node: &str,
        messages: &mut Vec<ServiceMessageBuilder>,
    ) {
        todo!()
    }

    fn create_test_suite_started_message(suite: &str) -> ServiceMessageBuilder {
        todo!()
    }

    fn create_test_suite_finished_message(suite: &str) -> ServiceMessageBuilder {
        ServiceMessageBuilder::test_suite_finished(&suite.name()).add_attribute("nodeId", suite)
    }

    fn create_test_started_message(test: &str) -> ServiceMessageBuilder {
        todo!()
    }

    fn create_test_failed_message(
        test: &str,
        failed_message: &str,
        rustc_version: Option<&Version>,
    ) -> ServiceMessageBuilder {
        todo!()
    }

    fn create_test_finished_message(test: &str, duration: &str) -> ServiceMessageBuilder {
        ServiceMessageBuilder::test_finished(&test.name())
            .add_attribute("nodeId", test)
            .add_attribute("duration", duration)
    }

    fn create_test_ignored_message(test: &str) -> ServiceMessageBuilder {
        ServiceMessageBuilder::test_ignored(&test.name()).add_attribute("nodeId", test)
    }

    fn create_test_std_out_message(test: &str, stdout: &str) -> ServiceMessageBuilder {
        ServiceMessageBuilder::test_std_out(&test.name())
            .add_attribute("nodeId", test)
            .add_attribute("out", stdout)
    }

    fn create_test_count_message(test_count: &str) -> ServiceMessageBuilder {
        ServiceMessageBuilder::new("testCount").add_attribute("count", test_count)
    }

    fn parse_failed_test_output(output: &str) -> FailedTestOutput {
        todo!()
    }

    fn parse_error_message(
        failed_message: &str,
        rustc_version: Option<&Version>,
    ) -> Option<ErrorMessage> {
        todo!()
    }

    fn find_lib_target_for_package_name(db: &RoverDb, package_name: &str) -> Option<Target> {
        todo!()
    }
}

trait NodeIdExt {
    /// `target_name-xxxxxxxxxxxxxxxx::name1::name2` -> `name2`,
    /// `target_name-xxxxxxxxxxxxxxxx` -> `target_name`, tagged to distinguish a doc-test suite
    /// from a lib suite.
    fn name(&self) -> String;

    fn parent(&self) -> &str;
}

impl NodeIdExt for str {
    fn name(&self) -> String {
        todo!()
    }

    fn parent(&self) -> &str {
        match self.rfind(CargoTestEventsConverter::NAME_SEPARATOR) {
            Some(index) => &self[..index],
            None => CargoTestEventsConverter::ROOT_SUITE,
        }
    }
}

/// The states of [`CargoTestEventsConverter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum State {
    /// Processes messages pending the next start message ("running" / "doc-tests").
    StartMessage,
    /// The next message contains the name of the executable file.
    ExecutableName,
    /// The next message contains the name of the package with doc-tests.
    DoctestsPackageName,
}

fn unescape(s: &str) -> String {
    todo!()
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct FailedTestOutput {
    stdout: String,
    failed_message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ErrorMessage {
    message: String,
    diff: Option<DiffResult>,
    backtrace: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct DiffResult {
    left: String,
    right: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
struct LibtestSuiteMessage {
    #[serde(rename = "type")]
    type_: String,
    event: String,
    test_count: String,
}

impl LibtestSuiteMessage {
    fn from_json(json: &Map<String, Value>) -> Option<LibtestSuiteMessage> {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
struct LibtestTestMessage {
    #[serde(rename = "type")]
    type_: String,
    event: String,
    name: String,
    stdout: Option<String>,
}

impl LibtestTestMessage {
    fn from_json(json: &Map<String, Value>) -> Option<LibtestTestMessage> {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
struct LibtestBenchMessage {
    #[serde(rename = "type")]
    type_: String,
    name: String,
    median: String,
    deviation: String,
}

impl LibtestBenchMessage {
    fn from_json(json: &Map<String, Value>) -> Option<LibtestBenchMessage> {
        todo!()
    }
}
