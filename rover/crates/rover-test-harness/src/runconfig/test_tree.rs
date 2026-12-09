//! The test tree of a test run the way the IntelliJ test console builds it from test events
//! (`GeneralIdBasedToSMTRunnerEventsConvertor`): `SMTestProxy` nodes with their states,
//! durations, locations and printed output.

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use rover_ide::runconfig::test::ServiceMessageBuilder;
use rustc_hash::FxHashMap;

use crate::hooks::ExecutionEvent;

/// The node id of the root in test events.
const ROOT_NODE_ID: &str = "0";

/// The state of a node, `TestStateInfo.Magnitude`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Magnitude {
    Skipped,
    Complete,
    NotRun,
    Running,
    Terminated,
    Ignored,
    Failed,
    Error,
    Passed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    NotRun,
    Running,
    Passed,
    Failed {
        error: bool,
    },
    Ignored,
    Terminated,
    /// A finished suite: its magnitude comes from its children, `SuiteFinishedState`.
    SuiteFinished,
}

/// What a node prints in the console, in order: its output and its children.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Printable {
    Text(String),
    Child(usize),
}

/// The expected and actual values of a failed comparison, `DiffHyperlink`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestDiff {
    /// `getLeft()`, the `expected` attribute of the failure.
    pub left: String,
    /// `getRight()`, the `actual` attribute of the failure.
    pub right: String,
}

#[derive(Debug, Clone)]
struct Node {
    name: String,
    is_suite: bool,
    location_url: Option<String>,
    state: State,
    children: Vec<usize>,
    printables: Vec<Printable>,
    error_message: Option<String>,
    diff: Option<TestDiff>,
    duration: Option<u64>,
}

impl Node {
    fn new(name: String, is_suite: bool, location_url: Option<String>) -> Node {
        Node {
            name,
            is_suite,
            location_url,
            state: State::NotRun,
            children: Vec::new(),
            printables: Vec::new(),
            error_message: None,
            diff: None,
            duration: None,
        }
    }
}

/// The tests of a run, `SMTestProxy.SMRootTestProxy` and its descendants.
#[derive(Debug, Clone)]
pub struct TestTree {
    nodes: Vec<Node>,
    is_tests_reporter_attached: bool,
}

const ROOT: usize = 0;

impl TestTree {
    /// The tree the test console shows after receiving `events` and the end of the process.
    pub fn from_events(events: &[ExecutionEvent]) -> TestTree {
        let mut builder = TreeBuilder::new();
        for event in events {
            builder.on_event(event);
        }
        builder.finish()
    }

    pub fn root(&self) -> TestProxy<'_> {
        TestProxy {
            tree: self,
            index: ROOT,
        }
    }
}

/// A node of a [`TestTree`], `SMTestProxy`.
#[derive(Clone, Copy)]
pub struct TestProxy<'a> {
    tree: &'a TestTree,
    index: usize,
}

impl fmt::Debug for TestProxy<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestProxy")
            .field("name", &self.name())
            .field("magnitude", &self.magnitude())
            .finish()
    }
}

impl<'a> TestProxy<'a> {
    fn node(&self) -> &'a Node {
        &self.tree.nodes[self.index]
    }

    fn proxy(&self, index: usize) -> TestProxy<'a> {
        TestProxy {
            tree: self.tree,
            index,
        }
    }

    pub fn is_root(&self) -> bool {
        self.index == ROOT
    }

    pub fn name(&self) -> &'a str {
        &self.node().name
    }

    pub fn is_suite(&self) -> bool {
        self.node().is_suite
    }

    pub fn children(&self) -> impl Iterator<Item = TestProxy<'a>> + 'a {
        let tree = self.tree;
        self.node()
            .children
            .iter()
            .map(move |&index| TestProxy { tree, index })
    }

    /// The `locationHint` of the node, e.g. `cargo:test://sandbox::test`.
    pub fn location_url(&self) -> Option<&'a str> {
        self.node().location_url.as_deref()
    }

    /// `getErrorMessage`: the message of the failure.
    pub fn error_message(&self) -> Option<&'a str> {
        self.node().error_message.as_deref()
    }

    /// `getDiffViewerProvider`: the compared values of a failed comparison.
    pub fn diff_viewer_provider(&self) -> Option<&'a TestDiff> {
        self.node().diff.as_ref()
    }

    /// `isTestsReporterAttached` of the root.
    pub fn is_tests_reporter_attached(&self) -> bool {
        self.tree.is_tests_reporter_attached
    }

    pub fn magnitude(&self) -> Magnitude {
        match self.node().state {
            State::NotRun => Magnitude::NotRun,
            State::Running => Magnitude::Running,
            State::Passed => Magnitude::Passed,
            State::Failed { error: false } => Magnitude::Failed,
            State::Failed { error: true } => Magnitude::Error,
            State::Ignored => Magnitude::Ignored,
            State::Terminated => Magnitude::Terminated,
            State::SuiteFinished => self.finished_suite_magnitude(),
        }
    }

    /// `SMTestProxy.determineSuiteStateOnFinished`.
    fn finished_suite_magnitude(&self) -> Magnitude {
        if self.node().children.is_empty() {
            return Magnitude::Complete;
        }
        if !self.is_defect() {
            return Magnitude::Passed;
        }
        if self.contains_test_with(Magnitude::Error) {
            Magnitude::Error
        } else if self.contains_test_with(Magnitude::Failed) {
            Magnitude::Failed
        } else {
            Magnitude::Ignored
        }
    }

    fn contains_test_with(&self, magnitude: Magnitude) -> bool {
        self.children().any(|child| {
            if child.is_suite() {
                child.contains_test_with(magnitude)
            } else {
                child.magnitude() == magnitude
            }
        })
    }

    /// `isDefect`: failed, ignored or terminated, or a suite with such a descendant.
    pub fn is_defect(&self) -> bool {
        match self.node().state {
            State::Failed { .. } | State::Ignored | State::Terminated => true,
            State::SuiteFinished | State::Running if self.is_suite() => {
                self.children().any(|it| it.is_defect())
            }
            _ => false,
        }
    }

    pub fn is_passed(&self) -> bool {
        matches!(
            self.magnitude(),
            Magnitude::Skipped | Magnitude::Complete | Magnitude::Passed
        )
    }

    pub fn is_ignored(&self) -> bool {
        self.magnitude() == Magnitude::Ignored
    }

    pub fn was_terminated(&self) -> bool {
        self.node().state == State::Terminated
    }

    /// The duration in milliseconds; for suites, the sum of the known durations of the
    /// children.
    pub fn duration(&self) -> Option<u64> {
        if !self.is_suite() && !self.is_root() {
            return self.node().duration;
        }
        self.children()
            .filter_map(|it| it.duration())
            .fold(None, |sum, it| Some(sum.unwrap_or(0) + it))
    }

    /// Everything the node and its descendants print, `printOn`.
    pub fn printed_text(&self) -> String {
        let mut out = String::new();
        self.print_on(&mut out);
        out
    }

    fn print_on(&self, out: &mut String) {
        for printable in &self.node().printables {
            match printable {
                Printable::Text(text) => out.push_str(text),
                Printable::Child(index) => self.proxy(*index).print_on(out),
            }
        }
    }

    /// The node whose names from the root joined with `::` are `full_name`,
    /// `CargoTestRunnerTestBase.findTestByName`.
    #[track_caller]
    pub fn find_test_by_name(&self, full_name: &str) -> TestProxy<'a> {
        fn find<'a>(
            test: TestProxy<'a>,
            full_name: &str,
            buffer: &mut Vec<&'a str>,
        ) -> Option<TestProxy<'a>> {
            if !test.is_root() {
                buffer.push(test.name());
            }
            if buffer.join("::") == full_name {
                return Some(test);
            }
            for child in test.children() {
                if let Some(result) = find(child, full_name, buffer) {
                    return Some(result);
                }
            }
            if !test.is_root() {
                buffer.pop();
            }
            None
        }
        find(*self, full_name, &mut Vec::new()).expect("Could not find the test")
    }
}

struct TreeBuilder {
    nodes: Vec<Node>,
    by_id: FxHashMap<String, usize>,
    running_tests: Vec<usize>,
    is_tests_reporter_attached: bool,
}

impl TreeBuilder {
    fn new() -> TreeBuilder {
        let mut root = Node::new("[root]".to_owned(), true, None);
        root.state = State::Running;
        root.printables.push(Printable::Text(format!(
            "Testing started at {} ...\n",
            current_time()
        )));
        let mut by_id = FxHashMap::default();
        by_id.insert(ROOT_NODE_ID.to_owned(), ROOT);
        TreeBuilder {
            nodes: vec![root],
            by_id,
            running_tests: Vec::new(),
            is_tests_reporter_attached: false,
        }
    }

    fn on_event(&mut self, event: &ExecutionEvent) {
        match event {
            ExecutionEvent::Text { text, .. } => {
                let active = self.running_tests.first().copied().unwrap_or(ROOT);
                self.add_output(active, text);
            }
            ExecutionEvent::ConvertedText { .. } => {}
            ExecutionEvent::TestEvent(message) => self.on_message(message),
            ExecutionEvent::TestsReporterAttached => self.is_tests_reporter_attached = true,
        }
    }

    fn add_output(&mut self, index: usize, text: &str) {
        self.nodes[index]
            .printables
            .push(Printable::Text(text.to_owned()));
    }

    fn node_of(&self, message: &ServiceMessageBuilder) -> Option<usize> {
        let id = message.attributes.get("nodeId")?;
        self.by_id.get(id).copied()
    }

    fn on_message(&mut self, message: &ServiceMessageBuilder) {
        let attribute = |name: &str| message.attributes.get(name).map(String::as_str);
        match message.name.as_str() {
            "testSuiteStarted" | "testStarted" => {
                let is_suite = message.name == "testSuiteStarted";
                let Some(id) = attribute("nodeId") else {
                    return;
                };
                let parent = attribute("parentNodeId")
                    .and_then(|it| self.by_id.get(it).copied())
                    .unwrap_or(ROOT);
                let mut node = Node::new(
                    attribute("name").unwrap_or_default().to_owned(),
                    is_suite,
                    attribute("locationHint").map(str::to_owned),
                );
                node.state = State::Running;
                let index = self.nodes.len();
                self.nodes.push(node);
                self.nodes[parent].children.push(index);
                self.nodes[parent].printables.push(Printable::Child(index));
                self.by_id.insert(id.to_owned(), index);
                if !is_suite {
                    self.running_tests.push(index);
                }
            }
            "testStdOut" | "testStdErr" => {
                if let Some(index) = self.node_of(message) {
                    self.add_output(index, attribute("out").unwrap_or_default());
                }
            }
            "testFailed" => {
                let Some(index) = self.node_of(message) else {
                    return;
                };
                let failure_message = attribute("message").unwrap_or_default();
                let details = attribute("details").unwrap_or_default();
                let error = attribute("error") == Some("true");
                let node = &mut self.nodes[index];
                node.state = State::Failed { error };
                node.error_message = Some(failure_message.to_owned());
                if let (Some(expected), Some(actual)) = (attribute("expected"), attribute("actual"))
                {
                    node.diff = Some(TestDiff {
                        left: expected.to_owned(),
                        right: actual.to_owned(),
                    });
                }
                if let Some(text) = error_presentation(failure_message, details) {
                    node.printables.push(Printable::Text(format!("\n{text}")));
                }
            }
            "testIgnored" => {
                if let Some(index) = self.node_of(message) {
                    self.nodes[index].state = State::Ignored;
                    self.running_tests.retain(|it| *it != index);
                }
            }
            "testFinished" => {
                let Some(index) = self.node_of(message) else {
                    return;
                };
                let node = &mut self.nodes[index];
                node.duration = attribute("duration").and_then(|it| it.parse().ok());
                if node.state == State::Running {
                    node.state = State::Passed;
                }
                self.running_tests.retain(|it| *it != index);
            }
            "testSuiteFinished" => {
                if let Some(index) = self.node_of(message)
                    && self.nodes[index].state == State::Running
                {
                    self.nodes[index].state = State::SuiteFinished;
                }
            }
            _ => {}
        }
    }

    /// `onFinishTesting`: tests still running are terminated, suites and the root finished.
    fn finish(mut self) -> TestTree {
        for index in std::mem::take(&mut self.running_tests) {
            self.nodes[index].state = State::Terminated;
        }
        for node in &mut self.nodes {
            if node.is_suite && node.state == State::Running {
                node.state = State::SuiteFinished;
            }
        }
        TestTree {
            nodes: self.nodes,
            is_tests_reporter_attached: self.is_tests_reporter_attached,
        }
    }
}

/// The text a failure prints, `TestFailedState.buildErrorPresentationText`.
fn error_presentation(message: &str, stack_trace: &str) -> Option<String> {
    let mut text = if message.trim().is_empty() {
        String::new()
    } else {
        message.to_owned()
    };
    if !stack_trace.trim().is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(stack_trace);
    }
    (!text.is_empty()).then_some(text)
}

/// The current time of day (UTC) as `HH:MM`.
fn current_time() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |it| it.as_secs());
    format!("{:02}:{:02}", seconds / 3600 % 24, seconds / 60 % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hooks::ProcessTextKind;

    fn message(name: &str, attributes: &[(&str, &str)]) -> ExecutionEvent {
        let mut builder = ServiceMessageBuilder::new(name);
        for (key, value) in attributes {
            builder = builder.add_attribute(*key, *value);
        }
        ExecutionEvent::TestEvent(builder)
    }

    fn format(test: TestProxy<'_>, level: usize, out: &mut String) {
        out.push_str(&".".repeat(level));
        out.push_str(test.name());
        out.push_str(if test.is_passed() {
            "(+)"
        } else if test.is_ignored() {
            "(~)"
        } else {
            "(-)"
        });
        for child in test.children() {
            out.push('\n');
            format(child, level + 1, out);
        }
    }

    #[test]
    fn builds_tree_from_test_events() {
        let tree = TestTree::from_events(&[
            ExecutionEvent::Text {
                text: "Running\n".to_owned(),
                kind: ProcessTextKind::Stderr,
            },
            ExecutionEvent::TestsReporterAttached,
            message(
                "testSuiteStarted",
                &[
                    ("name", "sandbox"),
                    ("nodeId", "sandbox"),
                    ("parentNodeId", "0"),
                ],
            ),
            message(
                "testStarted",
                &[
                    ("name", "a"),
                    ("nodeId", "sandbox::a"),
                    ("parentNodeId", "sandbox"),
                ],
            ),
            message("testStdOut", &[("nodeId", "sandbox::a"), ("out", "out\n")]),
            message(
                "testFailed",
                &[
                    ("nodeId", "sandbox::a"),
                    ("message", "boom"),
                    ("details", "thread 'a' panicked"),
                    ("expected", "2"),
                    ("actual", "1"),
                ],
            ),
            message(
                "testFinished",
                &[("nodeId", "sandbox::a"), ("duration", "3")],
            ),
            message(
                "testStarted",
                &[
                    ("name", "b"),
                    ("nodeId", "sandbox::b"),
                    ("parentNodeId", "sandbox"),
                ],
            ),
            message(
                "testFinished",
                &[("nodeId", "sandbox::b"), ("duration", "4")],
            ),
            message(
                "testStarted",
                &[
                    ("name", "c"),
                    ("nodeId", "sandbox::c"),
                    ("parentNodeId", "sandbox"),
                ],
            ),
            message("testIgnored", &[("nodeId", "sandbox::c")]),
            message("testSuiteFinished", &[("nodeId", "sandbox")]),
        ]);
        let root = tree.root();
        let mut formatted = String::new();
        format(root, 0, &mut formatted);
        assert_eq!(formatted, "[root](-)\n.sandbox(-)\n..a(-)\n..b(+)\n..c(~)");
        let a = root.find_test_by_name("sandbox::a");
        assert_eq!(a.error_message(), Some("boom"));
        assert_eq!(
            a.diff_viewer_provider().map(|it| it.left.as_str()),
            Some("2")
        );
        assert_eq!(a.printed_text(), "out\n\nboom\nthread 'a' panicked");
        assert_eq!(root.find_test_by_name("sandbox").duration(), Some(7));
        assert!(root.is_tests_reporter_attached());
        assert!(root.printed_text().contains("Running\n"));
    }
}
