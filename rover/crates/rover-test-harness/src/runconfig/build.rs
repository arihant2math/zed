//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/cargo/runconfig/buildtool/CargoBuildTest.kt
//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/cargo/runconfig/buildtool/TestBuildViewManager.kt

use std::fmt;
use std::mem;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use parking_lot::Mutex;
use rover_base::cancel::{CancellationSource, CancellationToken};
use rover_cargo::toolchain::CargoCommandLine;
use rover_ide::runconfig::buildtool::{
    BuildEvent, BuildEventId, BuildProgress, CargoBuildResult, EventResult, MessageEventKind,
};
use rover_ide::runconfig::command::CargoCommandConfiguration;
use rustc_hash::FxHashMap;

use crate::hooks::{BuildViewEvent, expect_hook};
use crate::toolchain::{RsWithToolchainTestBase, ToolchainFixture};

/// A progress indicator recording the texts it shows, `MockProgressIndicator`.
#[derive(Default)]
pub struct MockProgressIndicator {
    cancellation: CancellationSource,
    text_history: Mutex<Vec<String>>,
}

impl MockProgressIndicator {
    pub fn new() -> MockProgressIndicator {
        MockProgressIndicator::default()
    }

    pub fn cancel(&self) {
        self.cancellation.cancel();
    }

    /// The texts set with `setText` and `setText2`, in order.
    pub fn text_history(&self) -> Vec<String> {
        self.text_history.lock().clone()
    }
}

impl BuildProgress for MockProgressIndicator {
    fn cancellation_token(&self) -> CancellationToken {
        self.cancellation.token()
    }

    fn push_state(&self) {}

    fn pop_state(&self) {}

    fn set_text(&self, text: &str) {
        self.text_history.lock().push(text.to_owned());
    }

    fn set_text2(&self, text: &str) {
        self.text_history.lock().push(text.to_owned());
    }

    fn set_indeterminate(&self, _indeterminate: bool) {}

    fn set_fraction(&self, _fraction: f64) {}
}

/// A build event as compared by the tests: `MyBuildEvent` and its subclasses for expected
/// events, the received event for actual ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeEvent {
    StartBuild {
        message: String,
        build_title: String,
    },
    FinishBuild {
        message: String,
        result: EventResult,
    },
    Start {
        message: String,
    },
    Finish {
        message: String,
        result: EventResult,
    },
    Message {
        message: String,
        kind: MessageEventKind,
    },
}

impl TreeEvent {
    pub fn message(&self) -> &str {
        match self {
            TreeEvent::StartBuild { message, .. }
            | TreeEvent::FinishBuild { message, .. }
            | TreeEvent::Start { message }
            | TreeEvent::Finish { message, .. }
            | TreeEvent::Message { message, .. } => message,
        }
    }

    /// `MyBuildEvent.equals`: whether the received event `actual` is this expected event. A
    /// start (finish) build event is also a start (finish) event, and results are compared by
    /// their kind only.
    fn matches(&self, actual: &TreeEvent) -> bool {
        if self.message() != actual.message() {
            return false;
        }
        let same_result = |expected: &EventResult, actual: &EventResult| {
            mem::discriminant(expected) == mem::discriminant(actual)
        };
        match (self, actual) {
            (
                TreeEvent::StartBuild { build_title, .. },
                TreeEvent::StartBuild {
                    build_title: actual_title,
                    ..
                },
            ) => build_title == actual_title,
            (TreeEvent::Start { .. }, TreeEvent::Start { .. } | TreeEvent::StartBuild { .. }) => {
                true
            }
            (
                TreeEvent::FinishBuild { result, .. },
                TreeEvent::FinishBuild {
                    result: actual_result,
                    ..
                },
            ) => same_result(result, actual_result),
            (
                TreeEvent::Finish { result, .. },
                TreeEvent::Finish {
                    result: actual_result,
                    ..
                }
                | TreeEvent::FinishBuild {
                    result: actual_result,
                    ..
                },
            ) => same_result(result, actual_result),
            (
                TreeEvent::Message { kind, .. },
                TreeEvent::Message {
                    kind: actual_kind, ..
                },
            ) => kind == actual_kind,
            _ => false,
        }
    }
}

impl fmt::Display for TreeEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TreeEvent::StartBuild {
                message,
                build_title,
            } => write!(
                f,
                "StartBuildEvent(message='{message}', buildTitle='{build_title}')"
            ),
            TreeEvent::FinishBuild { message, result } => {
                write!(
                    f,
                    "FinishBuildEvent(message='{message}', result={result:?})"
                )
            }
            TreeEvent::Start { message } => write!(f, "StartEvent(message='{message}')"),
            TreeEvent::Finish { message, result } => {
                write!(f, "FinishEvent(message='{message}', result={result:?})")
            }
            TreeEvent::Message { message, kind } => {
                write!(f, "MessageEvent(message='{message}', kind={kind:?})")
            }
        }
    }
}

/// A node of the tree of build events, `EventTreeNode`. `unordered_group_id` is `-1` for
/// ordered nodes; consecutive nodes of the same group may come in any order.
#[derive(Debug, Clone)]
pub enum EventTreeNode {
    Single {
        event: TreeEvent,
        unordered_group_id: i32,
    },
    Parent {
        children: Vec<EventTreeNode>,
        unordered_group_id: i32,
    },
}

impl EventTreeNode {
    fn unordered_group_id(&self) -> i32 {
        match self {
            EventTreeNode::Single {
                unordered_group_id, ..
            }
            | EventTreeNode::Parent {
                unordered_group_id, ..
            } => *unordered_group_id,
        }
    }

    fn first_message(&self) -> &str {
        match self {
            EventTreeNode::Single { event, .. } => event.message(),
            EventTreeNode::Parent { children, .. } => {
                children.first().map_or("", EventTreeNode::first_message)
            }
        }
    }

    /// `EventTreeNode.equals` of an expected node with a received one.
    pub fn matches(&self, actual: &EventTreeNode) -> bool {
        match (self, actual) {
            (
                EventTreeNode::Single { event, .. },
                EventTreeNode::Single {
                    event: actual_event,
                    ..
                },
            ) => event.matches(actual_event),
            (
                EventTreeNode::Parent { children, .. },
                EventTreeNode::Parent {
                    children: actual_children,
                    ..
                },
            ) => children_match(children, actual_children),
            _ => false,
        }
    }

    fn tree_representation(&self, out: &mut String, level: usize) {
        match self {
            EventTreeNode::Single { event, .. } => {
                out.push_str(&" ".repeat(level));
                out.push_str(&event.to_string());
            }
            EventTreeNode::Parent { children, .. } => {
                for child in children {
                    match child {
                        EventTreeNode::Parent { .. } => child.tree_representation(out, level + 2),
                        EventTreeNode::Single { .. } => {
                            child.tree_representation(out, level);
                            out.push('\n');
                        }
                    }
                }
            }
        }
    }
}

impl fmt::Display for EventTreeNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = String::new();
        self.tree_representation(&mut out, 0);
        f.write_str(&out)
    }
}

/// `ParentEventNode.equals`: groups of consecutive children of the same unordered group are
/// compared sorted by their first message.
fn children_match(expected: &[EventTreeNode], actual: &[EventTreeNode]) -> bool {
    if expected.len() != actual.len() {
        return false;
    }
    let mut index = 0;
    while index < expected.len() {
        let group = expected[index].unordered_group_id();
        let start = index;
        while index < expected.len() && expected[index].unordered_group_id() == group {
            index += 1;
        }
        let sort_if_needed = |nodes: &[EventTreeNode]| {
            let mut nodes: Vec<EventTreeNode> = nodes.to_vec();
            if group != -1 {
                nodes.sort_by(|a, b| a.first_message().cmp(b.first_message()));
            }
            nodes
        };
        let sub_children = sort_if_needed(&expected[start..index]);
        let other_sub_children = sort_if_needed(&actual[start..index]);
        if !sub_children
            .iter()
            .zip(&other_sub_children)
            .all(|(expected, actual)| expected.matches(actual))
        {
            return false;
        }
    }
    true
}

/// The key of a node list of [`TestBuildViewManager`]: the event id, or a fresh key for
/// message events, which never share their id.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum EventKey {
    Id(BuildEventId),
    Unique(usize),
}

#[derive(Debug, Clone)]
enum RecordedNode {
    Single(TreeEvent),
    List(usize),
}

/// The build tool window of the tests, recording the received events as a tree.
#[derive(Debug, Default)]
pub struct TestBuildViewManager {
    lists: Vec<Vec<RecordedNode>>,
    events: FxHashMap<EventKey, usize>,
    root: Option<usize>,
}

impl TestBuildViewManager {
    pub fn new() -> TestBuildViewManager {
        TestBuildViewManager::default()
    }

    /// `onEvent`.
    #[track_caller]
    pub fn on_event(&mut self, event: BuildViewEvent) {
        let (key, parent, event, is_start_build) = match event {
            BuildViewEvent::StartBuild {
                id,
                message,
                build_title,
            } => (
                EventKey::Id(id),
                None,
                TreeEvent::StartBuild {
                    message,
                    build_title,
                },
                true,
            ),
            BuildViewEvent::FinishBuild {
                id,
                message,
                result,
            } => (
                EventKey::Id(id),
                None,
                TreeEvent::FinishBuild { message, result },
                false,
            ),
            BuildViewEvent::Event(BuildEvent::Output(_)) => return,
            BuildViewEvent::Event(BuildEvent::Start(event)) => (
                EventKey::Id(event.id),
                event.parent_id,
                TreeEvent::Start {
                    message: event.message,
                },
                false,
            ),
            BuildViewEvent::Event(BuildEvent::Finish(event)) => (
                EventKey::Id(event.id),
                event.parent_id,
                TreeEvent::Finish {
                    message: event.message,
                    result: event.result,
                },
                false,
            ),
            BuildViewEvent::Event(BuildEvent::Message(event)) => (
                EventKey::Unique(self.lists.len()),
                event.parent_id,
                TreeEvent::Message {
                    message: event.message,
                    kind: event.kind,
                },
                false,
            ),
        };
        let list = match self.events.get(&key) {
            Some(&list) => list,
            None => {
                let list = self.lists.len();
                self.lists.push(Vec::new());
                self.events.insert(key, list);
                if let Some(parent) = parent {
                    let parent_list = *self
                        .events
                        .get(&EventKey::Id(parent.clone()))
                        .unwrap_or_else(|| panic!("no events of the parent {parent:?}"));
                    self.lists[parent_list].push(RecordedNode::List(list));
                }
                if is_start_build {
                    self.root = Some(list);
                }
                list
            }
        };
        self.lists[list].push(RecordedNode::Single(event));
    }

    /// `rootNode`: the events of the build, if a build started.
    pub fn root_node(&self) -> Option<EventTreeNode> {
        self.root.map(|it| self.parent_node(it))
    }

    fn parent_node(&self, list: usize) -> EventTreeNode {
        EventTreeNode::Parent {
            children: self.lists[list]
                .iter()
                .map(|it| match it {
                    RecordedNode::Single(event) => EventTreeNode::Single {
                        event: event.clone(),
                        unordered_group_id: -1,
                    },
                    RecordedNode::List(list) => self.parent_node(*list),
                })
                .collect(),
            unordered_group_id: -1,
        }
    }
}

/// Builds the expected tree of build events, `EventTreeBuilder`.
pub struct EventTreeBuilder<'a> {
    events: &'a mut Vec<EventTreeNode>,
    unordered_group_id: i32,
    unordered_group_counter: i32,
}

impl<'a> EventTreeBuilder<'a> {
    fn new(events: &'a mut Vec<EventTreeNode>, unordered_group_id: i32) -> EventTreeBuilder<'a> {
        EventTreeBuilder {
            events,
            unordered_group_id,
            unordered_group_counter: 0,
        }
    }

    /// The events of a child of the current event.
    pub fn event_tree(&mut self, build: impl FnOnce(&mut EventTreeBuilder<'_>)) {
        let mut children = Vec::new();
        build(&mut EventTreeBuilder::new(&mut children, -1));
        self.events.push(EventTreeNode::Parent {
            children,
            unordered_group_id: self.unordered_group_id,
        });
    }

    /// Events that may come in any order.
    pub fn unordered(&mut self, build: impl FnOnce(&mut EventTreeBuilder<'_>)) {
        let group = self.unordered_group_counter;
        self.unordered_group_counter += 1;
        build(&mut EventTreeBuilder::new(self.events, group));
    }

    pub fn start_build_event(&mut self, message: &str, build_title: &str) {
        self.event(TreeEvent::StartBuild {
            message: message.to_owned(),
            build_title: build_title.to_owned(),
        });
    }

    pub fn finish_build_event(&mut self, message: &str, result: EventResult) {
        self.event(TreeEvent::FinishBuild {
            message: message.to_owned(),
            result,
        });
    }

    pub fn start_event(&mut self, message: &str) {
        self.event(TreeEvent::Start {
            message: message.to_owned(),
        });
    }

    pub fn finish_event(&mut self, message: &str, result: EventResult) {
        self.event(TreeEvent::Finish {
            message: message.to_owned(),
            result,
        });
    }

    pub fn message_event(&mut self, message: &str, kind: MessageEventKind) {
        self.event_tree(|it| {
            it.event(TreeEvent::Message {
                message: message.to_owned(),
                kind,
            })
        });
    }

    pub fn event(&mut self, event: TreeEvent) {
        self.events.push(EventTreeNode::Single {
            event,
            unordered_group_id: self.unordered_group_id,
        });
    }
}

/// `SuccessResultImpl()`.
pub fn success_result() -> EventResult {
    EventResult::Success {
        is_up_to_date: false,
    }
}

/// `FailureResultImpl()`.
pub fn failure_result() -> EventResult {
    EventResult::Failure
}

/// `SkippedResultImpl()`.
pub fn skipped_result() -> EventResult {
    EventResult::Skipped
}

/// The expected outcome of a build, the arguments of `checkResult`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedBuildResult<'a> {
    pub message: &'a str,
    pub errors: i32,
    pub warnings: i32,
    pub succeeded: bool,
    pub canceled: bool,
}

impl Default for ExpectedBuildResult<'_> {
    fn default() -> Self {
        ExpectedBuildResult {
            message: "Build finished",
            errors: 0,
            warnings: 0,
            succeeded: true,
            canceled: false,
        }
    }
}

/// `CargoBuildTest`: a toolchain test with the build tool window and the progress indicator
/// replaced by recording ones.
pub struct CargoBuildFixture {
    fixture: ToolchainFixture,
    test_build_view_manager: TestBuildViewManager,
    mock_progress_indicator: Arc<MockProgressIndicator>,
    selected_configuration: Option<CargoCommandConfiguration>,
    last_build_command_line: Option<CargoCommandLine>,
}

impl Deref for CargoBuildFixture {
    type Target = ToolchainFixture;

    fn deref(&self) -> &ToolchainFixture {
        &self.fixture
    }
}

impl DerefMut for CargoBuildFixture {
    fn deref_mut(&mut self) -> &mut ToolchainFixture {
        &mut self.fixture
    }
}

impl CargoBuildFixture {
    /// Runs `body` like [`RsWithToolchainTestBase::run`] with the `CargoBuildTest` set up.
    #[track_caller]
    pub fn run(base: &RsWithToolchainTestBase, body: impl FnOnce(&mut CargoBuildFixture)) {
        base.run_with(
            |fixture| CargoBuildFixture {
                fixture,
                test_build_view_manager: TestBuildViewManager::new(),
                mock_progress_indicator: Arc::new(MockProgressIndicator::new()),
                selected_configuration: None,
                last_build_command_line: None,
            },
            body,
        );
    }

    /// `CargoBuildManager.mockProgressIndicator`.
    pub fn mock_progress_indicator(&self) -> &MockProgressIndicator {
        &self.mock_progress_indicator
    }

    /// `RunConfigurationTestBase.buildProject(command)`: builds the project with
    /// `CargoBuildManager`.
    #[track_caller]
    pub fn build_project_with(&mut self, command: &str) -> CargoBuildResult {
        self.fixture.save_all_documents();
        let configuration = self.fixture.create_configuration(command);
        let indicator: Arc<dyn BuildProgress> = self.mock_progress_indicator.clone();
        let view = &mut self.test_build_view_manager;
        expect_hook(self.fixture.hooks().build(
            self.fixture.db(),
            &configuration,
            indicator,
            &mut |event| view.on_event(event),
        ))
    }

    /// `RunManager.selectedConfiguration = configuration`.
    pub fn set_selected_configuration(&mut self, configuration: Option<CargoCommandConfiguration>) {
        self.selected_configuration = configuration;
    }

    /// `RunManager.selectedConfiguration`.
    pub fn selected_configuration(&self) -> Option<&CargoCommandConfiguration> {
        self.selected_configuration.as_ref()
    }

    /// Performs the `Rust.Build` action, `RsBuildAction.performForContext`, and waits for the
    /// builds it starts to finish.
    #[track_caller]
    pub fn perform_build_action(&mut self) {
        self.fixture.save_all_documents();
        let indicator: Arc<dyn BuildProgress> = self.mock_progress_indicator.clone();
        let view = &mut self.test_build_view_manager;
        let command_line = expect_hook(self.fixture.hooks().perform_build_action(
            self.fixture.db(),
            self.selected_configuration.as_ref(),
            indicator,
            &mut |event| view.on_event(event),
        ));
        if command_line.is_some() {
            self.last_build_command_line = command_line;
        }
    }

    /// `CargoBuildManager.lastBuildCommandLine`: the command line of the last build started by
    /// [`CargoBuildFixture::perform_build_action`].
    pub fn last_build_command_line(&self) -> Option<&CargoCommandLine> {
        self.last_build_command_line.as_ref()
    }

    /// `buildProject()` with the default `build` command.
    #[track_caller]
    pub fn build(&mut self) -> CargoBuildResult {
        self.build_project_with("build")
    }

    /// `checkResult`.
    #[track_caller]
    pub fn check_result(actual: &CargoBuildResult, expected: ExpectedBuildResult<'_>) {
        assert_eq!(expected.message, actual.message);
        assert_eq!(expected.errors, actual.errors);
        assert_eq!(expected.warnings, actual.warnings);
        assert_eq!(expected.succeeded, actual.succeeded);
        assert_eq!(expected.canceled, actual.canceled);
    }

    /// `checkEvents`: compares the received build events with the tree built by `build`.
    #[track_caller]
    pub fn check_events(&self, build: impl FnOnce(&mut EventTreeBuilder<'_>)) {
        let mut events = Vec::new();
        build(&mut EventTreeBuilder::new(&mut events, -1));
        let expected = (!events.is_empty()).then_some(EventTreeNode::Parent {
            children: events,
            unordered_group_id: -1,
        });
        let actual = self.test_build_view_manager.root_node();
        let equal = match (&expected, &actual) {
            (None, None) => true,
            (Some(expected), Some(actual)) => expected.matches(actual),
            _ => false,
        };
        let render = |node: &Option<EventTreeNode>| {
            node.as_ref()
                .map_or_else(|| "null".to_owned(), ToString::to_string)
        };
        assert!(
            equal,
            "build events differ\n--- expected\n{}\n--- actual\n{}",
            render(&expected),
            render(&actual)
        );
    }

    /// `checkProgressIndicator`: the texts shown by the progress indicator, text and details
    /// joined, consecutive duplicates removed and the tasks of `Building...` sorted.
    #[track_caller]
    pub fn check_progress_indicator(&self, expected_texts: &[&str]) {
        let progress_prefix = "Building... ";
        let history = self.mock_progress_indicator.text_history();
        let mut actual_texts: Vec<String> = Vec::new();
        for pair in history.as_chunks::<2>().0 {
            let line = pair
                .iter()
                .filter(|it| !it.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join(" ");
            if actual_texts.last() != Some(&line) {
                actual_texts.push(line);
            }
        }
        let actual_texts: Vec<String> = actual_texts
            .into_iter()
            .map(|line| match line.strip_prefix(progress_prefix) {
                Some(tasks) => {
                    let mut tasks: Vec<&str> = tasks.split(", ").collect();
                    tasks.sort_unstable();
                    format!("{progress_prefix}{}", tasks.join(", "))
                }
                None => line,
            })
            .collect();
        assert_eq!(expected_texts, actual_texts);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unordered_groups_match_in_any_order() {
        let mut expected = Vec::new();
        {
            let mut builder = EventTreeBuilder::new(&mut expected, -1);
            builder.start_build_event("Build running...", "Run Cargo Command");
            builder.unordered(|it| {
                it.event_tree(|it| it.start_event("Compiling a"));
                it.event_tree(|it| it.start_event("Compiling b"));
            });
        }
        let expected = EventTreeNode::Parent {
            children: expected,
            unordered_group_id: -1,
        };
        let mut view = TestBuildViewManager::new();
        let build_id = BuildEventId::new_object();
        view.on_event(BuildViewEvent::StartBuild {
            id: build_id.clone(),
            message: "Build running...".to_owned(),
            build_title: "Run Cargo Command".to_owned(),
        });
        for name in ["Compiling b", "Compiling a"] {
            view.on_event(BuildViewEvent::Event(BuildEvent::Start(
                rover_ide::runconfig::buildtool::StartEvent {
                    id: name.into(),
                    parent_id: Some(build_id.clone()),
                    event_time: 0,
                    message: name.to_owned(),
                },
            )));
        }
        assert!(expected.matches(&view.root_node().unwrap()));
    }
}
