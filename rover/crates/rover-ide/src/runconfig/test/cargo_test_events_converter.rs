//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/test/CargoTestEventsConverter.kt

use std::fmt;
use std::sync::LazyLock;
use std::time::Instant;

use indexmap::{IndexMap, IndexSet};
use regex::Regex;
use rover_base::openapiext::JsonUtils;
use rover_base::openapiext::ProcessOutputType;
use rover_cargo::project::model::impl_::CargoProjectImplExt;
use rover_cargo::project::settings::{RustProjectSettingsService, toolchain};
use rover_cargo::project::workspace::{PackageOrigin, Target};
use rover_cargo::util::ParametersListUtil;
use rover_db::RoverDb;
use rustc_hash::{FxHashMap, FxHashSet};
use semver::Version;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use super::cargo_test_locator::CargoTestLocator;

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

    fn visit_service_message(
        &mut self,
        message: &ServiceMessageBuilder,
        output_type: ProcessOutputType,
    );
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

/// Since this version, the panic hook starts its message with a line break.
static RUSTC_1_86_BETA: LazyLock<Version> =
    LazyLock::new(|| Version::parse("1.86.0-beta").expect("invariant: valid version"));

static NAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""name":\s*"(?<name>[^"]+)""#).expect("invariant: valid regex"));

static LINE_NUMBER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s+\(line\s+(?<line>\d+)\)\s*").expect("invariant: valid regex"));

static ERROR_MESSAGE_RE_OLD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?ms)thread '.*' panicked at '(?<fullMessage>(assertion failed: `\(left (?<sign>.*) right\)`\s*left: `(?<left>.*?)`,\s*right: `(?<right>.*?)`(: )?)?(?<message>.*))',",
    )
    .expect("invariant: valid regex")
});

static ERROR_MESSAGE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?ms)thread '.*'(?: \(\d+\))? panicked at (\S*)\n(?<fullMessage>(assertion `left (?<sign>.*) right` failed(: )?)?(?<message>.*?)\n\s*(left: (?<left>.*?)\n\s*right: (?<right>.*?)\n)?)(note|stack backtrace):",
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
        self.handle_start_message(db, text);

        let escaped_text = NAME_RE.replace_all(text, |captures: &regex::Captures<'_>| {
            captures[0].replace('\\', "\\\\")
        });
        let Some(json_object) = JsonUtils::try_parse_json_object(Some(&escaped_text), true) else {
            return false;
        };
        if self.handle_test_message(&json_object, output_type, visitor) {
            return true;
        }
        self.handle_suite_message(&json_object, output_type, visitor);
        // Unknown json messages are not printed
        true
    }

    fn handle_start_message(&mut self, db: &RoverDb, text: &str) {
        match self.converter_state {
            State::StartMessage => {
                let clean = text.trim().to_lowercase();
                self.converter_state = if clean == "running" {
                    State::ExecutableName
                } else if clean == "doc-tests" {
                    State::DoctestsPackageName
                } else if text.contains(Self::TARGET_PATH_PART) {
                    let executable_name = ParametersListUtil::parse(text)
                        .first()
                        .map(|it| substring_before_last(substring_after_last(it, "/"), "."))
                        .filter(|it| !it.is_empty())
                        .map(str::to_owned);
                    let Some(executable_name) = executable_name else {
                        tracing::error!("Can't parse the executable name: {text}");
                        return;
                    };
                    self.suites_stack.push(executable_name);
                    State::StartMessage
                } else {
                    return;
                };
            }
            State::ExecutableName => {
                let separator = db
                    .try_service::<RustProjectSettingsService>()
                    .and_then(|settings| toolchain(&settings))
                    .map_or(std::path::MAIN_SEPARATOR_STR.to_owned(), |toolchain| {
                        toolchain.file_separator().to_owned()
                    });
                let executable_name =
                    substring_before_last(substring_after_last(text.trim(), &separator), ".");
                let executable_name = executable_name.strip_suffix(')').unwrap_or(executable_name);
                if executable_name.is_empty() {
                    tracing::error!("Can't parse the executable name: {text}");
                    return;
                }
                self.suites_stack.push(executable_name.to_owned());
                self.converter_state = State::StartMessage;
            }
            State::DoctestsPackageName => {
                // package-name -> target_name-#idoctests
                // `rustdoc` produces package name instead of target name, but since only library targets can have
                // doctests we can find the corresponding lib target
                let package_name = text.trim();
                let lib_target_name = Self::find_lib_target_for_package_name(db, package_name)
                    .map(|it| it.norm_name());
                let target_name_with_suffix = format!(
                    "{}-{}{}",
                    lib_target_name.as_deref().unwrap_or(package_name),
                    self.doctest_package_counter,
                    Self::DOCTESTS_SUFFIX
                );
                self.doctest_package_counter += 1;
                self.suites_stack.push(target_name_with_suffix);
                self.converter_state = State::StartMessage;
            }
        }
    }

    fn handle_test_message(
        &mut self,
        json_object: &Map<String, Value>,
        output_type: ProcessOutputType,
        visitor: &mut dyn ServiceMessageVisitor,
    ) -> bool {
        let service_messages =
            if let Some(test_message) = LibtestTestMessage::from_json(json_object) {
                // Parse `rustdoc` test name:
                // src/lib.rs - qualifiedName (line #i) -> qualifiedName (line #i)
                let qualified_name = substring_after(&test_message.name, " - ");
                let fixed_message = LibtestTestMessage {
                    name: format!("{}::{qualified_name}", self.target()),
                    ..test_message
                };
                let Some(messages) =
                    self.create_service_messages_for_libtest_test_message(&fixed_message)
                else {
                    return false;
                };
                messages
            } else if let Some(bench_message) = LibtestBenchMessage::from_json(json_object) {
                let fixed_message = LibtestBenchMessage {
                    name: format!("{}::{}", self.target(), bench_message.name),
                    ..bench_message
                };
                self.create_service_messages_for_libtest_bench_message(&fixed_message)
            } else {
                return false;
            };
        for message in &service_messages {
            visitor.visit_service_message(message, output_type);
        }
        true
    }

    fn handle_suite_message(
        &mut self,
        json_object: &Map<String, Value>,
        output_type: ProcessOutputType,
        visitor: &mut dyn ServiceMessageVisitor,
    ) -> bool {
        let Some(suite_message) = LibtestSuiteMessage::from_json(json_object) else {
            return false;
        };
        let Some(messages) =
            self.create_service_messages_for_libtest_suite_message(&suite_message, visitor)
        else {
            return false;
        };
        for message in &messages {
            visitor.visit_service_message(message, output_type);
        }
        true
    }

    fn create_service_messages_for_libtest_test_message(
        &mut self,
        test_message: &LibtestTestMessage,
    ) -> Option<Vec<ServiceMessageBuilder>> {
        let mut messages = Vec::new();
        let name = test_message.name.as_str();
        match test_message.event.as_str() {
            "started" => {
                self.record_test_start_time(name);
                self.recursively_init_containing_suite(name, &mut messages);
                self.record_suite_child_started(name);
                messages.push(Self::create_test_started_message(name));
            }
            "ok" => {
                let duration = self.get_test_duration(name);
                if let Some(stdout) = test_message.stdout.as_deref().filter(|it| !it.is_empty()) {
                    messages.push(Self::create_test_std_out_message(name, stdout));
                }
                messages.push(Self::create_test_finished_message(name, &duration));
                self.record_suite_child_finished(name);
                self.process_finished_suites(&mut messages);
            }
            "failed" => {
                let duration = self.get_test_duration(name);
                let FailedTestOutput {
                    stdout,
                    failed_message,
                } = Self::parse_failed_test_output(
                    test_message.stdout.as_deref().unwrap_or(""),
                    self.rustc_version.as_ref(),
                );
                if !stdout.is_empty() {
                    messages.push(Self::create_test_std_out_message(
                        name,
                        &format!("{stdout}\n"),
                    ));
                }
                messages.push(Self::create_test_failed_message(
                    name,
                    &failed_message,
                    self.rustc_version.as_ref(),
                ));
                messages.push(Self::create_test_finished_message(name, &duration));
                self.record_suite_child_finished(name);
                self.process_finished_suites(&mut messages);
            }
            "ignored" => messages.push(Self::create_test_ignored_message(name)),
            _ => return None,
        }
        Some(messages)
    }

    fn create_service_messages_for_libtest_bench_message(
        &mut self,
        bench_message: &LibtestBenchMessage,
    ) -> Vec<ServiceMessageBuilder> {
        let mut messages = Vec::new();
        let result = format!(
            "{} ns/iter (+/- {})\n",
            bench_message.median, bench_message.deviation
        );
        messages.push(Self::create_test_std_out_message(
            &bench_message.name,
            &result,
        ));
        let duration = self.get_test_duration(&bench_message.name);
        messages.push(Self::create_test_finished_message(
            &bench_message.name,
            &duration,
        ));
        self.record_suite_child_finished(&bench_message.name);
        self.process_finished_suites(&mut messages);
        messages
    }

    fn create_service_messages_for_libtest_suite_message(
        &mut self,
        suite_message: &LibtestSuiteMessage,
        visitor: &mut dyn ServiceMessageVisitor,
    ) -> Option<Vec<ServiceMessageBuilder>> {
        let mut messages = Vec::new();
        match suite_message.event.as_str() {
            "started" => {
                visitor.on_tests_reporter_attached();
                let test_count = suite_message.test_count.as_deref()?;
                if test_count.parse::<i32>().ok()? == 0 {
                    return Some(Vec::new());
                }
                messages.push(Self::create_test_suite_started_message(self.target()));
                messages.push(Self::create_test_count_message(test_count));
            }
            "ok" | "failed" => {
                messages.extend(
                    self.pending_finished_suites
                        .drain(..)
                        .map(|it| Self::create_test_suite_finished_message(&it)),
                );
                messages.extend(
                    self.suites_stack
                        .drain(..)
                        .rev()
                        .map(|it| Self::create_test_suite_finished_message(&it)),
                );
                self.tests_start_times.clear();
            }
            _ => return None,
        }
        Some(messages)
    }

    fn record_test_start_time(&mut self, test: &str) {
        self.tests_start_times
            .insert(test.to_owned(), Instant::now());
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
        match self.tests_start_times.get(test) {
            Some(start_time) => start_time.elapsed().as_millis().to_string(),
            None => Self::ROOT_SUITE.to_owned(),
        }
    }

    fn process_finished_suites(&mut self, messages: &mut Vec<ServiceMessageBuilder>) {
        let finished: Vec<NodeId> = self
            .pending_finished_suites
            .iter()
            .filter(|suite| self.get_not_finished_children(suite).is_empty())
            .cloned()
            .collect();
        for suite in finished {
            messages.push(Self::create_test_suite_finished_message(&suite));
            self.pending_finished_suites.shift_remove(&suite);
        }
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
        let suite = node.parent().to_owned();
        if suite == self.target() {
            // Already initialized
            return;
        }

        // Pop all non-parent suites from the stack and finish them
        while suite != self.current_suite()
            && !suite.starts_with(&format!("{}{}", self.current_suite(), Self::NAME_SEPARATOR))
        {
            let Some(last_suite) = self.suites_stack.pop() else {
                tracing::error!("The suites stack is empty while initializing `{suite}`");
                break;
            };
            self.pending_finished_suites.insert(last_suite);
        }
        self.process_finished_suites(messages);

        // Already initialized
        if suite == self.current_suite() {
            return;
        }

        // Initialize parents
        self.recursively_init_containing_suite(&suite, messages);

        // Initialize the current suite
        messages.push(Self::create_test_suite_started_message(&suite));
        self.record_suite_child_started(&suite);
        self.suites_stack.push(suite);
    }

    fn create_test_suite_started_message(suite: &str) -> ServiceMessageBuilder {
        ServiceMessageBuilder::test_suite_started(&suite.name())
            .add_attribute("nodeId", suite)
            .add_attribute("parentNodeId", suite.parent())
            .add_attribute("locationHint", CargoTestLocator::get_test_url(suite))
    }

    fn create_test_suite_finished_message(suite: &str) -> ServiceMessageBuilder {
        ServiceMessageBuilder::test_suite_finished(&suite.name()).add_attribute("nodeId", suite)
    }

    fn create_test_started_message(test: &str) -> ServiceMessageBuilder {
        // target_name::name1::name2 (line i) -> target_name::name1::name2# i
        let name = LINE_NUMBER_RE.replace_all(test, |captures: &regex::Captures<'_>| {
            let line = &captures["line"];
            match line.parse::<i32>() {
                Ok(line) => format!("#{line}"),
                Err(_) => format!("#{line}"),
            }
        });
        ServiceMessageBuilder::test_started(&test.name())
            .add_attribute("nodeId", test)
            .add_attribute("parentNodeId", test.parent())
            .add_attribute("locationHint", CargoTestLocator::get_test_url(&name))
    }

    fn create_test_failed_message(
        test: &str,
        failed_message: &str,
        rustc_version: Option<&Version>,
    ) -> ServiceMessageBuilder {
        let mut builder = ServiceMessageBuilder::test_failed(&test.name())
            .add_attribute("nodeId", test)
            .add_attribute("details", failed_message);
        match Self::parse_error_message(failed_message, rustc_version) {
            None => builder = builder.add_attribute("message", ""),
            Some(ErrorMessage { message, diff, .. }) => {
                builder = builder.add_attribute("message", message);
                if let Some(diff) = diff {
                    builder = builder
                        .add_attribute("actual", diff.left)
                        .add_attribute("expected", diff.right);
                }
            }
        }
        builder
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

    fn parse_failed_test_output(output: &str, rustc_version: Option<&Version>) -> FailedTestOutput {
        let is_stdout_line = |line: &str| {
            !line
                .trim_start()
                .get(..6)
                .is_some_and(|it| it.eq_ignore_ascii_case("thread"))
        };
        let lines = line_sequence(output);
        let failed_message_start = lines.iter().take_while(|line| is_stdout_line(line)).count();
        let panic_starts_with_line_break =
            rustc_version.is_some_and(|version| version >= &*RUSTC_1_86_BETA);
        let stdout_len = if panic_starts_with_line_break
            && failed_message_start < lines.len()
            && lines[..failed_message_start].last() == Some(&"")
        {
            failed_message_start - 1
        } else {
            failed_message_start
        };
        FailedTestOutput {
            stdout: lines[..stdout_len].join("\n"),
            failed_message: lines[failed_message_start..].join("\n"),
        }
    }

    fn parse_error_message(
        failed_message: &str,
        rustc_version: Option<&Version>,
    ) -> Option<ErrorMessage> {
        let regex = match rustc_version {
            Some(version) if version >= &*RUSTC_1_73_BETA => &*ERROR_MESSAGE_RE,
            _ => &*ERROR_MESSAGE_RE_OLD,
        };
        let captures = regex.captures(failed_message)?;
        let message = captures
            .name("message")
            .map(|it| it.as_str())
            .filter(|it| !it.is_empty())
            .or_else(|| captures.name("fullMessage").map(|it| it.as_str()))?
            .to_owned();

        let diff = if captures.name("sign").is_some_and(|it| it.as_str() == "==") {
            let left = captures.name("left").map(|it| unescape(it.as_str()));
            let right = captures.name("right").map(|it| unescape(it.as_str()));
            left.zip(right)
                .map(|(left, right)| DiffResult { left, right })
        } else {
            None
        };

        Some(ErrorMessage {
            message,
            diff,
            backtrace: None,
        })
    }

    fn find_lib_target_for_package_name(db: &RoverDb, package_name: &str) -> Option<Target> {
        db.cargo_projects()?
            .all_packages()
            .into_iter()
            .filter(|it| it.origin() == PackageOrigin::Workspace)
            .filter_map(|it| it.lib_target())
            .find(|it| it.pkg().name() == package_name)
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
        if let Some((_, name)) = self.rsplit_once(CargoTestEventsConverter::NAME_SEPARATOR) {
            // target_name-xxxxxxxxxxxxxxxx::name1::name2 -> name2
            name.to_owned()
        } else {
            // target_name-xxxxxxxxxxxxxxxx -> target_name
            let target_name = substring_before_last(self, "-");
            // Add a tag to distinguish a doc-test suite from a lib suite
            if self.ends_with(CargoTestEventsConverter::DOCTESTS_SUFFIX) {
                format!("{target_name} (doc-tests)")
            } else {
                target_name.to_owned()
            }
        }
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

fn substring_after<'a>(s: &'a str, delimiter: &str) -> &'a str {
    s.split_once(delimiter).map_or(s, |(_, after)| after)
}

fn substring_after_last<'a>(s: &'a str, delimiter: &str) -> &'a str {
    s.rsplit_once(delimiter).map_or(s, |(_, after)| after)
}

fn substring_before_last<'a>(s: &'a str, delimiter: &str) -> &'a str {
    s.rsplit_once(delimiter).map_or(s, |(before, _)| before)
}

/// Splits `s` on `\r\n`, `\n` and `\r`, keeping the trailing empty line.
fn line_sequence(s: &str) -> Vec<&str> {
    let bytes = s.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => {
                lines.push(&s[start..i]);
                i += 1;
                start = i;
            }
            b'\r' => {
                lines.push(&s[start..i]);
                i += if bytes.get(i + 1) == Some(&b'\n') {
                    2
                } else {
                    1
                };
                start = i;
            }
            _ => i += 1,
        }
    }
    lines.push(&s[start..]);
    lines
}

fn unescape(s: &str) -> String {
    unquote_string(&unescape_string_characters(s))
}

/// Unescapes Java-style escape sequences: `\n`, `\uXXXX`, octal escapes, etc.
fn unescape_string_characters(s: &str) -> String {
    let chars: Vec<u16> = s.encode_utf16().collect();
    let length = chars.len();
    let is_octal_digit = |c: u16| (u16::from(b'0')..=u16::from(b'7')).contains(&c);
    let mut buffer: Vec<u16> = Vec::with_capacity(length);
    let mut escaped = false;
    let mut idx = 0;
    while idx < length {
        let ch = chars[idx];
        if !escaped {
            if ch == u16::from(b'\\') {
                escaped = true;
            } else {
                buffer.push(ch);
            }
        } else {
            let mut octal_escape_max_length = 2;
            match u8::try_from(ch).ok() {
                Some(b'n') => buffer.push(u16::from(b'\n')),
                Some(b'r') => buffer.push(u16::from(b'\r')),
                Some(b'b') => buffer.push(0x08),
                Some(b't') => buffer.push(u16::from(b'\t')),
                Some(b'f') => buffer.push(0x0c),
                Some(b'u') => {
                    let code = if idx + 4 < length {
                        String::from_utf16(&chars[idx + 1..idx + 5])
                            .ok()
                            .filter(|it| it.bytes().all(|b| b.is_ascii_hexdigit()))
                            .and_then(|it| u16::from_str_radix(&it, 16).ok())
                    } else {
                        None
                    };
                    match code {
                        Some(code) => {
                            idx += 4;
                            buffer.push(code);
                        }
                        None => buffer.extend("\\u".encode_utf16()),
                    }
                }
                Some(b'0'..=b'3' | b'4'..=b'7') => {
                    if ch <= u16::from(b'3') {
                        octal_escape_max_length = 3;
                    }
                    let mut escape_end = idx + 1;
                    while escape_end < length
                        && escape_end < idx + octal_escape_max_length
                        && is_octal_digit(chars[escape_end])
                    {
                        escape_end += 1;
                    }
                    let value = chars[idx..escape_end]
                        .iter()
                        .fold(0u16, |acc, &digit| acc * 8 + (digit - u16::from(b'0')));
                    buffer.push(value);
                    idx = escape_end - 1;
                }
                _ => buffer.push(ch),
            }
            escaped = false;
        }
        idx += 1;
    }
    if escaped {
        buffer.push(u16::from(b'\\'));
    }
    String::from_utf16_lossy(&buffer)
}

/// Removes the paired quotation marks (`"` or `'`) surrounding `s`.
fn unquote_string(s: &str) -> String {
    let mut chars = s.chars();
    match (chars.next(), chars.next_back()) {
        (Some(first @ ('\'' | '"')), Some(last)) if first == last => chars.as_str().to_owned(),
        _ => s.to_owned(),
    }
}

fn lenient_string<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    lenient_optional_string(deserializer)?
        .ok_or_else(|| serde::de::Error::custom("expected a string"))
}

/// Deserializes a string like Gson does: numbers and booleans are read as their text.
fn lenient_optional_string<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    match Value::deserialize(deserializer)? {
        Value::Null => Ok(None),
        Value::String(value) => Ok(Some(value)),
        Value::Number(value) => Ok(Some(value.to_string())),
        Value::Bool(value) => Ok(Some(value.to_string())),
        _ => Err(serde::de::Error::custom("expected a string")),
    }
}

fn libtest_message<T: for<'de> Deserialize<'de>>(
    json: &Map<String, Value>,
    type_: &str,
) -> Option<T> {
    if json.get("type")?.as_str()? != type_ {
        return None;
    }
    T::deserialize(json.clone()).ok()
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
    #[serde(rename = "type", deserialize_with = "lenient_string")]
    type_: String,
    #[serde(deserialize_with = "lenient_string")]
    event: String,
    #[serde(default, deserialize_with = "lenient_optional_string")]
    test_count: Option<String>,
}

impl LibtestSuiteMessage {
    fn from_json(json: &Map<String, Value>) -> Option<LibtestSuiteMessage> {
        libtest_message(json, "suite")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
struct LibtestTestMessage {
    #[serde(rename = "type", deserialize_with = "lenient_string")]
    type_: String,
    #[serde(deserialize_with = "lenient_string")]
    event: String,
    #[serde(deserialize_with = "lenient_string")]
    name: String,
    #[serde(default, deserialize_with = "lenient_optional_string")]
    stdout: Option<String>,
}

impl LibtestTestMessage {
    fn from_json(json: &Map<String, Value>) -> Option<LibtestTestMessage> {
        libtest_message(json, "test")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
struct LibtestBenchMessage {
    #[serde(rename = "type", deserialize_with = "lenient_string")]
    type_: String,
    #[serde(deserialize_with = "lenient_string")]
    name: String,
    #[serde(deserialize_with = "lenient_string")]
    median: String,
    #[serde(deserialize_with = "lenient_string")]
    deviation: String,
}

impl LibtestBenchMessage {
    fn from_json(json: &Map<String, Value>) -> Option<LibtestBenchMessage> {
        libtest_message(json, "bench")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_id_name_and_parent() {
        assert_eq!("foo-0123456789abcdef::a::b".name(), "b");
        assert_eq!(
            "foo-0123456789abcdef::a::b".parent(),
            "foo-0123456789abcdef::a"
        );
        assert_eq!("foo-0123456789abcdef".name(), "foo");
        assert_eq!("foo-0123456789abcdef".parent(), "0");
        assert_eq!("foo-0doctests".name(), "foo (doc-tests)");
    }

    #[test]
    fn unescapes_like_intellij() {
        assert_eq!(unescape(r#""a\nb""#), "a\nb");
        assert_eq!(unescape(r"\u0041\101\\"), "AA\\");
        assert_eq!(unescape(r"\u00"), "\\u00");
        assert_eq!(unescape("'x'"), "x");
        assert_eq!(unescape("'"), "'");
    }

    #[test]
    fn splits_failed_test_output() {
        let output = "out 1\nout 2\n  thread 'x' panicked at src/lib.rs:1:1:\nboom\n";
        assert_eq!(
            CargoTestEventsConverter::parse_failed_test_output(output, None),
            FailedTestOutput {
                stdout: "out 1\nout 2".to_owned(),
                failed_message: "  thread 'x' panicked at src/lib.rs:1:1:\nboom\n".to_owned(),
            }
        );
        assert_eq!(
            CargoTestEventsConverter::parse_failed_test_output("", None),
            FailedTestOutput {
                stdout: String::new(),
                failed_message: String::new(),
            }
        );
    }

    #[test]
    fn drops_line_break_before_panic_message() {
        let version = Version::parse("1.86.0").unwrap();
        let output = "out\n\n\nthread 'x' (1) panicked at src/lib.rs:1:1:\nboom\n";
        assert_eq!(
            CargoTestEventsConverter::parse_failed_test_output(output, Some(&version)),
            FailedTestOutput {
                stdout: "out\n".to_owned(),
                failed_message: "thread 'x' (1) panicked at src/lib.rs:1:1:\nboom\n".to_owned(),
            }
        );
        assert_eq!(
            CargoTestEventsConverter::parse_failed_test_output(
                "\nthread 'x' (1) panicked at src/lib.rs:1:1:\nboom\n",
                Some(&version)
            )
            .stdout,
            ""
        );
    }

    #[test]
    fn parses_assertion_message_with_thread_id() {
        let message = "thread 'foo' (42) panicked at src/lib.rs:3:5:\nassertion `left == right` failed\n  left: 1\n right: 2\nstack backtrace:\n";
        let version = Version::parse("1.91.0").unwrap();
        let parsed =
            CargoTestEventsConverter::parse_error_message(message, Some(&version)).unwrap();
        assert_eq!(
            parsed.message,
            "assertion `left == right` failed\n  left: 1\n right: 2\n"
        );
        assert_eq!(
            parsed.diff,
            Some(DiffResult {
                left: "1".to_owned(),
                right: "2".to_owned()
            })
        );
    }

    #[test]
    fn parses_assertion_message() {
        let message = "thread 'foo' panicked at src/lib.rs:3:5:\nassertion `left == right` failed\n  left: \"a\"\n right: \"b\"\nnote: run with `RUST_BACKTRACE=1`";
        let version = Version::parse("1.73.0").unwrap();
        let parsed =
            CargoTestEventsConverter::parse_error_message(message, Some(&version)).unwrap();
        assert_eq!(
            parsed.diff,
            Some(DiffResult {
                left: "a".to_owned(),
                right: "b".to_owned()
            })
        );
    }

    #[test]
    fn parses_old_assertion_message() {
        let message = "thread 'foo' panicked at 'assertion failed: `(left == right)`\n  left: `1`,\n right: `2`', src/lib.rs:3:5\nnote: run";
        let parsed = CargoTestEventsConverter::parse_error_message(message, None).unwrap();
        assert_eq!(
            parsed.diff,
            Some(DiffResult {
                left: "1".to_owned(),
                right: "2".to_owned()
            })
        );
    }

    #[test]
    fn libtest_messages_accept_numbers() {
        let json = serde_json::from_str::<Value>(
            r#"{ "type": "suite", "event": "started", "test_count": 3 }"#,
        )
        .unwrap();
        let Value::Object(json) = json else {
            unreachable!()
        };
        assert_eq!(
            LibtestSuiteMessage::from_json(&json).and_then(|it| it.test_count),
            Some("3".to_owned())
        );
        let json = serde_json::from_str::<Value>(
            r#"{ "type": "suite", "event": "ok", "passed": 1, "failed": 0, "exec_time": 0.1 }"#,
        )
        .unwrap();
        let Value::Object(json) = json else {
            unreachable!()
        };
        assert_eq!(
            LibtestSuiteMessage::from_json(&json).map(|it| it.event),
            Some("ok".to_owned())
        );
        assert!(LibtestTestMessage::from_json(&json).is_none());
    }

    #[test]
    fn line_sequence_keeps_trailing_empty_line() {
        assert_eq!(line_sequence("a\r\nb\rc\n"), ["a", "b", "c", ""]);
    }
}
