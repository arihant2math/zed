//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/console/RsConsoleRunner.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/console/RsConsoleView.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/console/RsConsoleActions.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/console/RsConsoleExecuteActionHandler.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/console/RsConsoleOptions.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/console/RunRustConsoleAction.kt
//!
//! The Evcxr Rust REPL console panel.

use std::{cell::RefCell, iter::Peekable, ops::Range, rc::Rc, str::Chars};

use anyhow::{Context as _, Result};
use collections::HashSet;
use db::kvp::KeyValueStore;
use editor::{
    CompletionProvider, Editor, HighlightKey, MultiBufferOffset, SelectionEffects, ToPoint as _,
    actions::MoveToEnd,
};
use gpui::{
    Action, AsyncWindowContext, Entity, EventEmitter, FocusHandle, Focusable, HighlightStyle, Hsla,
    KeyContext, Keystroke, Subscription, Task, UniformListScrollHandle, WeakEntity, uniform_list,
};
use language::{
    Buffer, BufferSnapshot, CharScopeContext, CodeLabel, language_settings::SoftWrap,
    point_from_lsp, point_to_lsp,
};
use lsp::{CompletionItem, CompletionTextEdit, Documentation, InsertTextFormat};
use project::{
    Completion, CompletionDisplayOptions, CompletionResponse, CompletionSource, Project,
    TaskSourceKind,
    lsp_store::{CompletionDocumentation, LspStoreEvent},
};
use serde::{Deserialize, Serialize};
use task::{TaskContext, TaskTemplate};
use text::{Bias, Point, ToOffset as _, ToPointUtf16 as _};
use ui::{
    Banner, ContextMenu, ListItem, PopoverMenu, PopoverMenuHandle, Tooltip, WithScrollbar,
    prelude::*,
};
use util::{ResultExt as _, TryFutureExt as _};
use workspace::{
    Workspace,
    dock::{DockPosition, Panel, PanelEvent},
    tasks::ScheduledTaskResult,
};

use crate::{
    RoverClient,
    actions::{
        ClearRustRepl, ExecuteRustRepl, RestartRustRepl, StartRustRepl, StopRustRepl,
        ToggleRustReplPanel, ToggleRustReplVariables,
    },
    client::{ServerNotification, parse_server_notification},
    protocol::{
        ConsoleComplete, ConsoleCompleteParams, ConsoleEval, ConsoleEvalParams,
        ConsoleOutputParams, ConsoleRestart, ConsoleSessionParams, ConsoleStart,
        ConsoleStartParams, ConsoleStartResult, ConsoleStop, ConsoleStream, ConsoleVariable,
        ConsoleVariables,
    },
};

const REPL_PANEL_KEY: &str = "RustReplPanel";
const RUST_LANGUAGE_NAME: &str = "Rust";
pub const PROMPT: &str = ">> ";
pub const INDENT_PROMPT: &str = ".. ";
const PLACEHOLDER: &str = "Ctrl+Enter to execute";
const NO_VARIABLES_TEXT: &str = "No variables yet";
const NOT_ENABLED_MESSAGE: &str = "Console is not enabled.";
const BUSY_MESSAGE: &str = "Previous command is still running. Please wait or stop the console.";
const NO_SERVER_MESSAGE: &str = "The rover language server is not running.";
const EVCXR_CRATE: &str = "evcxr_repl";
const EVCXR_MIN_VERSION: &str = "0.14.2";
const CLEAR_COMMAND: &str = ":clear";
const MAX_HISTORY_LEN: usize = 300;

pub fn init(cx: &mut App) {
    cx.observe_new(|workspace: &mut Workspace, _, _| {
        workspace.register_action(|workspace, _: &ToggleRustReplPanel, window, cx| {
            workspace.toggle_panel_focus::<RustReplPanel>(window, cx);
        });
        workspace.register_action(|workspace, _: &StartRustRepl, window, cx| {
            if let Some(panel) = workspace.focus_panel::<RustReplPanel>(window, cx) {
                panel.update(cx, |panel, cx| {
                    if !panel.state.is_running() {
                        panel.start(window, cx);
                    }
                });
            }
        });
    })
    .detach();
}

/// How a piece of the output log is styled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OutputKind {
    Stdout,
    Stderr,
    System,
    Prompt,
    Input,
}

impl OutputKind {
    const HIGHLIGHTED: [OutputKind; 3] =
        [OutputKind::Stderr, OutputKind::System, OutputKind::Prompt];

    fn highlight_key(self) -> HighlightKey {
        HighlightKey::ConsoleAnsiHighlight(self as usize)
    }

    fn color(self, cx: &App) -> Option<Hsla> {
        match self {
            OutputKind::Stdout | OutputKind::Input => None,
            OutputKind::Stderr => Some(cx.theme().status().error),
            OutputKind::System => Some(cx.theme().colors().text_muted),
            OutputKind::Prompt => Some(cx.theme().colors().text_accent),
        }
    }
}

impl From<ConsoleStream> for OutputKind {
    fn from(stream: ConsoleStream) -> Self {
        match stream {
            ConsoleStream::Stdout => OutputKind::Stdout,
            ConsoleStream::Stderr => OutputKind::Stderr,
            ConsoleStream::System => OutputKind::System,
        }
    }
}

/// Text appended to the output log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputChunk {
    pub kind: OutputKind,
    pub text: String,
}

impl OutputChunk {
    pub fn new(kind: OutputKind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
        }
    }
}

/// Assembles the output streams of the console into whole lines, so that a line written to
/// `stdout` in several pieces isn't interleaved with `stderr` output.
#[derive(Debug)]
pub struct OutputBuffer {
    stdout: String,
    stderr: String,
    system: String,
    at_line_start: bool,
}

impl Default for OutputBuffer {
    fn default() -> Self {
        Self {
            stdout: String::new(),
            stderr: String::new(),
            system: String::new(),
            at_line_start: true,
        }
    }
}

impl OutputBuffer {
    fn pending_mut(&mut self, stream: ConsoleStream) -> &mut String {
        match stream {
            ConsoleStream::Stdout => &mut self.stdout,
            ConsoleStream::Stderr => &mut self.stderr,
            ConsoleStream::System => &mut self.system,
        }
    }

    /// Buffers `text` of `stream`, returning the lines it completes.
    pub fn push(&mut self, stream: ConsoleStream, text: &str) -> Vec<OutputChunk> {
        let pending = self.pending_mut(stream);
        pending.extend(text.chars().filter(|&c| c != '\r'));
        let Some(end) = pending.rfind('\n') else {
            return Vec::new();
        };
        let complete: String = pending.drain(..=end).collect();
        self.emit(vec![OutputChunk::new(stream.into(), complete)])
    }

    /// Releases the incomplete lines of all streams.
    pub fn flush(&mut self) -> Vec<OutputChunk> {
        let chunks = [
            ConsoleStream::Stdout,
            ConsoleStream::Stderr,
            ConsoleStream::System,
        ]
        .into_iter()
        .filter_map(|stream| {
            let pending = std::mem::take(self.pending_mut(stream));
            (!pending.is_empty()).then(|| OutputChunk::new(stream.into(), pending))
        })
        .collect();
        self.emit(chunks)
    }

    /// Echoes a command with the console prompts, starting on a fresh line.
    pub fn echo(&mut self, code: &str) -> Vec<OutputChunk> {
        let mut chunks = Vec::new();
        if !self.at_line_start {
            chunks.push(OutputChunk::new(OutputKind::Stdout, "\n"));
        }
        for (ix, line) in code.split('\n').enumerate() {
            let prompt = if ix == 0 { PROMPT } else { INDENT_PROMPT };
            chunks.push(OutputChunk::new(OutputKind::Prompt, prompt));
            chunks.push(OutputChunk::new(OutputKind::Input, format!("{line}\n")));
        }
        self.emit(chunks)
    }

    /// A message of the console itself, on a line of its own.
    pub fn message(&mut self, message: &str) -> Vec<OutputChunk> {
        let mut chunks = self.flush();
        if !self.at_line_start {
            chunks.extend(self.emit(vec![OutputChunk::new(OutputKind::Stdout, "\n")]));
        }
        chunks.extend(self.emit(vec![OutputChunk::new(
            OutputKind::System,
            format!("{message}\n"),
        )]));
        chunks
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    fn emit(&mut self, chunks: Vec<OutputChunk>) -> Vec<OutputChunk> {
        if let Some(last) = chunks.iter().rev().find(|chunk| !chunk.text.is_empty()) {
            self.at_line_start = last.text.ends_with('\n');
        }
        chunks
    }
}

/// The commands executed in the console, navigable like a shell history.
#[derive(Debug, Default)]
pub struct CommandHistory {
    entries: Vec<String>,
    position: Option<usize>,
    draft: Option<String>,
}

impl CommandHistory {
    pub fn new(entries: Vec<String>) -> Self {
        let mut history = Self::default();
        for entry in entries {
            history.add(&entry);
        }
        history
    }

    /// The entries from the oldest to the most recent one.
    pub fn entries(&self) -> &[String] {
        &self.entries
    }

    pub fn add(&mut self, command: &str) {
        self.reset_navigation();
        let command = command.trim();
        if command.is_empty() {
            return;
        }
        self.entries.retain(|entry| entry != command);
        self.entries.push(command.to_string());
        if self.entries.len() > MAX_HISTORY_LEN {
            let excess = self.entries.len() - MAX_HISTORY_LEN;
            self.entries.drain(..excess);
        }
    }

    /// Moves to the previous entry, remembering `current` as the draft when leaving it.
    pub fn previous(&mut self, current: &str) -> Option<String> {
        let position = match self.position {
            None if self.entries.is_empty() => return None,
            None => {
                self.draft = Some(current.to_string());
                self.entries.len() - 1
            }
            Some(0) => return None,
            Some(position) => position - 1,
        };
        self.position = Some(position);
        Some(self.entries[position].clone())
    }

    /// Moves to the next entry, returning to the draft after the most recent one.
    pub fn next(&mut self) -> Option<String> {
        let position = self.position?;
        if position + 1 < self.entries.len() {
            self.position = Some(position + 1);
            Some(self.entries[position + 1].clone())
        } else {
            self.position = None;
            Some(self.draft.take().unwrap_or_default())
        }
    }

    pub fn reset_navigation(&mut self) {
        self.position = None;
        self.draft = None;
    }
}

/// A visible row of the variables tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VariableEntry {
    pub path: Vec<String>,
    pub depth: usize,
    pub name: SharedString,
    pub kind: SharedString,
    pub detail: Option<SharedString>,
    pub expandable: bool,
    pub expanded: bool,
}

/// The declarations of the commands executed so far, as an expandable tree.
#[derive(Debug, Default)]
pub struct VariablesTree {
    items: Vec<ConsoleVariable>,
    expanded: HashSet<Vec<String>>,
    entries: Vec<VariableEntry>,
}

impl VariablesTree {
    pub fn entries(&self) -> &[VariableEntry] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn set_items(&mut self, items: Vec<ConsoleVariable>) {
        self.items = items;
        self.flatten();
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.expanded.clear();
        self.entries.clear();
    }

    pub fn toggle_expanded(&mut self, path: &[String]) {
        if !self.expanded.remove(path) {
            self.expanded.insert(path.to_vec());
        }
        self.flatten();
    }

    fn flatten(&mut self) {
        fn visit(
            items: &[ConsoleVariable],
            path: &mut Vec<String>,
            expanded: &HashSet<Vec<String>>,
            entries: &mut Vec<VariableEntry>,
        ) {
            for item in items {
                path.push(item.name.clone());
                let is_expanded = expanded.contains(path.as_slice());
                entries.push(VariableEntry {
                    path: path.clone(),
                    depth: path.len() - 1,
                    name: item.name.clone().into(),
                    kind: item.kind.clone().into(),
                    detail: variable_detail(item).map(SharedString::from),
                    expandable: !item.children.is_empty(),
                    expanded: is_expanded,
                });
                if is_expanded {
                    visit(&item.children, path, expanded, entries);
                }
                path.pop();
            }
        }

        let mut entries = Vec::new();
        visit(&self.items, &mut Vec::new(), &self.expanded, &mut entries);
        self.entries = entries;
    }
}

fn variable_detail(variable: &ConsoleVariable) -> Option<String> {
    if !variable.type_text.is_empty() {
        Some(format!(": {}", variable.type_text))
    } else if !variable.detail.is_empty() && variable.detail != variable.name {
        Some(variable.detail.clone())
    } else {
        None
    }
}

fn variable_icon(kind: &str) -> IconName {
    match kind {
        "function" => IconName::Code,
        "struct" | "enum" | "type" | "impl" => IconName::Box,
        "trait" => IconName::Blocks,
        "module" => IconName::Folder,
        "field" | "variant" => IconName::Dash,
        _ => IconName::Hash,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionStatus {
    NotStarted,
    Starting,
    Running,
    Stopped,
    EvcxrMissing,
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecuteError {
    NotEnabled,
    Busy,
    Empty,
}

impl ExecuteError {
    pub fn message(self) -> Option<&'static str> {
        match self {
            ExecuteError::NotEnabled => Some(NOT_ENABLED_MESSAGE),
            ExecuteError::Busy => Some(BUSY_MESSAGE),
            ExecuteError::Empty => None,
        }
    }
}

/// A command accepted for execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Execution {
    pub session_id: String,
    pub code: String,
    pub chunks: Vec<OutputChunk>,
}

/// What a `rover/consoleOutput` notification changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutputUpdate {
    pub chunks: Vec<OutputChunk>,
    pub refresh_variables: bool,
}

impl OutputUpdate {
    fn extend(&mut self, other: OutputUpdate) {
        self.chunks.extend(other.chunks);
        self.refresh_variables |= other.refresh_variables;
    }
}

/// The state of the console session, independent of its presentation.
#[derive(Debug)]
pub struct ConsoleState {
    status: SessionStatus,
    session_id: Option<String>,
    executing: bool,
    output: OutputBuffer,
    history: CommandHistory,
    variables: VariablesTree,
    show_variables: bool,
    variables_stale: bool,
    early_output: Vec<ConsoleOutputParams>,
}

impl Default for ConsoleState {
    fn default() -> Self {
        Self::new(true, Vec::new())
    }
}

impl ConsoleState {
    pub fn new(show_variables: bool, history: Vec<String>) -> Self {
        Self {
            status: SessionStatus::NotStarted,
            session_id: None,
            executing: false,
            output: OutputBuffer::default(),
            history: CommandHistory::new(history),
            variables: VariablesTree::default(),
            show_variables,
            variables_stale: false,
            early_output: Vec::new(),
        }
    }

    pub fn status(&self) -> &SessionStatus {
        &self.status
    }

    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    pub fn is_running(&self) -> bool {
        self.status == SessionStatus::Running
    }

    pub fn is_executing(&self) -> bool {
        self.executing
    }

    pub fn history(&self) -> &CommandHistory {
        &self.history
    }

    pub fn history_mut(&mut self) -> &mut CommandHistory {
        &mut self.history
    }

    pub fn variables(&self) -> &VariablesTree {
        &self.variables
    }

    pub fn show_variables(&self) -> bool {
        self.show_variables
    }

    /// A new session is being started; output of other sessions is dropped and a new console
    /// starts with an empty log and no declarations.
    pub fn begin_start(&mut self) {
        self.status = SessionStatus::Starting;
        self.session_id = None;
        self.executing = false;
        self.output.clear();
        self.variables.clear();
        self.variables_stale = false;
        self.early_output.clear();
    }

    pub fn session_started(&mut self, result: ConsoleStartResult) -> OutputUpdate {
        if !result.evcxr_installed {
            self.status = SessionStatus::EvcxrMissing;
            self.early_output.clear();
            return OutputUpdate::default();
        }
        if let Some(error) = result.error {
            self.status = SessionStatus::Failed(error);
            self.early_output.clear();
            return OutputUpdate::default();
        }
        self.session_restarted(result.session_id)
    }

    /// The server runs the session `session_id`, replaying the output that arrived before
    /// the session was known.
    pub fn session_restarted(&mut self, session_id: String) -> OutputUpdate {
        self.status = SessionStatus::Running;
        self.session_id = Some(session_id);
        let mut update = OutputUpdate::default();
        for output in std::mem::take(&mut self.early_output) {
            update.extend(self.handle_output(output));
        }
        update
    }

    pub fn start_failed(&mut self, error: String) {
        self.status = SessionStatus::Failed(error);
        self.executing = false;
        self.early_output.clear();
    }

    /// The session was stopped; its remaining output is still shown.
    pub fn stop(&mut self) -> Vec<OutputChunk> {
        self.status = SessionStatus::Stopped;
        self.executing = false;
        self.output.flush()
    }

    pub fn server_stopped(&mut self) -> Vec<OutputChunk> {
        if !matches!(
            self.status,
            SessionStatus::Running | SessionStatus::Starting
        ) {
            return Vec::new();
        }
        self.status = SessionStatus::Stopped;
        self.executing = false;
        self.output.message(NO_SERVER_MESSAGE)
    }

    /// Starts executing `code`. Commands typed by the user are echoed and remembered in the
    /// history, the ones issued by the toolbar are not.
    pub fn begin_execution(
        &mut self,
        code: &str,
        from_input: bool,
    ) -> Result<Execution, ExecuteError> {
        let session_id = match (&self.status, &self.session_id) {
            (SessionStatus::Running, Some(session_id)) => session_id.clone(),
            _ => return Err(ExecuteError::NotEnabled),
        };
        if self.executing {
            return Err(ExecuteError::Busy);
        }
        let command = code.trim();
        if command.is_empty() {
            return Err(ExecuteError::Empty);
        }
        self.executing = true;
        if command == CLEAR_COMMAND {
            self.variables.clear();
        }
        let chunks = if from_input {
            self.history.add(code);
            let mut chunks = self.output.flush();
            chunks.extend(self.output.echo(code.trim_end()));
            chunks
        } else {
            Vec::new()
        };
        Ok(Execution {
            session_id,
            code: code.to_string(),
            chunks,
        })
    }

    /// The server didn't accept the command sent last.
    pub fn execution_rejected(&mut self) -> Vec<OutputChunk> {
        self.executing = false;
        self.output.message(NOT_ENABLED_MESSAGE)
    }

    pub fn handle_output(&mut self, output: ConsoleOutputParams) -> OutputUpdate {
        if self.session_id.as_deref() != Some(output.session_id.as_str()) {
            if self.status == SessionStatus::Starting {
                self.early_output.push(output);
            }
            return OutputUpdate::default();
        }
        let mut update = OutputUpdate {
            chunks: self.output.push(output.stream, &output.text),
            refresh_variables: false,
        };
        if let Some(finished) = output.execution_finished {
            update.chunks.extend(self.output.flush());
            self.executing = false;
            if finished.success {
                update.refresh_variables = self.variables_changed();
            }
        }
        update
    }

    fn variables_changed(&mut self) -> bool {
        if self.show_variables {
            true
        } else {
            self.variables_stale = true;
            false
        }
    }

    /// Shows or hides the variables pane, returning whether the variables must be fetched.
    pub fn set_show_variables(&mut self, show: bool) -> bool {
        if self.show_variables == show {
            return false;
        }
        self.show_variables = show;
        if show && self.is_running() {
            self.variables_stale = false;
            true
        } else {
            false
        }
    }

    pub fn set_variables(&mut self, session_id: &str, items: Vec<ConsoleVariable>) {
        if self.session_id.as_deref() == Some(session_id) {
            self.variables.set_items(items);
        }
    }

    pub fn toggle_variable(&mut self, path: &[String]) {
        self.variables.toggle_expanded(path);
    }

    pub fn clear_output(&mut self) {
        self.output.clear();
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SerializedDock {
    Left,
    Right,
    Bottom,
}

impl From<DockPosition> for SerializedDock {
    fn from(position: DockPosition) -> Self {
        match position {
            DockPosition::Left => SerializedDock::Left,
            DockPosition::Right => SerializedDock::Right,
            DockPosition::Bottom => SerializedDock::Bottom,
        }
    }
}

impl From<SerializedDock> for DockPosition {
    fn from(dock: SerializedDock) -> Self {
        match dock {
            SerializedDock::Left => DockPosition::Left,
            SerializedDock::Right => DockPosition::Right,
            SerializedDock::Bottom => DockPosition::Bottom,
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct SerializedReplPanel {
    #[serde(default)]
    dock: Option<SerializedDock>,
    #[serde(default)]
    show_variables: Option<bool>,
    #[serde(default)]
    history: Vec<String>,
}

pub struct RustReplPanel {
    workspace: WeakEntity<Workspace>,
    project: Entity<Project>,
    focus_handle: FocusHandle,
    output_editor: Entity<Editor>,
    input_editor: Entity<Editor>,
    state: ConsoleState,
    client: Option<RoverClient>,
    soft_wrap: bool,
    scroll_to_end: bool,
    position: DockPosition,
    variables_scroll_handle: UniformListScrollHandle,
    history_menu_handle: PopoverMenuHandle<ContextMenu>,
    session_task: Task<()>,
    variables_task: Task<()>,
    pending_serialization: Task<Option<()>>,
    _subscriptions: Vec<Subscription>,
}

impl RustReplPanel {
    pub async fn load(
        workspace: WeakEntity<Workspace>,
        mut cx: AsyncWindowContext,
    ) -> Result<Entity<Self>> {
        let serialized = match workspace
            .read_with(&cx, |workspace, _| Self::serialization_key(workspace))
            .ok()
            .flatten()
        {
            Some(key) => {
                let kvp = cx.update(|_, cx| KeyValueStore::global(cx))?;
                cx.background_spawn(async move { kvp.read_kvp(&key) })
                    .await
                    .context("loading Rust REPL panel")
                    .log_err()
                    .flatten()
                    .map(|panel| serde_json::from_str::<SerializedReplPanel>(&panel))
                    .transpose()
                    .log_err()
                    .flatten()
            }
            None => None,
        };

        workspace.update_in(&mut cx, |workspace, window, cx| {
            Self::new(workspace, serialized.unwrap_or_default(), window, cx)
        })
    }

    fn new(
        workspace: &mut Workspace,
        serialized: SerializedReplPanel,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Entity<Self> {
        let project = workspace.project().clone();
        let workspace_handle = cx.entity().downgrade();
        cx.new(|cx| {
            let output_editor = cx.new(|cx| {
                let mut editor = Editor::multi_line(window, cx);
                editor.set_read_only(true);
                editor.set_input_enabled(false);
                configure_console_editor(&mut editor, window, cx);
                editor
            });
            let panel = cx.weak_entity();
            let input_editor = cx.new(|cx| {
                let mut editor = Editor::multi_line(window, cx);
                editor.set_placeholder_text(PLACEHOLDER, window, cx);
                configure_console_editor(&mut editor, window, cx);
                editor.set_completion_provider(Some(Rc::new(ReplCompletionProvider(panel))));
                editor
            });
            Self::set_rust_language(&project, &input_editor, cx);

            let focus_handle = cx.focus_handle();
            let lsp_store = project.read(cx).lsp_store();
            let panel = cx.weak_entity();
            let subscriptions = vec![
                cx.subscribe_in(&lsp_store, window, |this, _, event, window, cx| {
                    this.on_lsp_store_event(event, window, cx)
                }),
                cx.on_focus(&focus_handle, window, |this, window, cx| {
                    this.input_editor.focus_handle(cx).focus(window, cx);
                }),
                cx.intercept_keystrokes(move |event, window, cx| {
                    let Some(panel) = panel.upgrade() else {
                        return;
                    };
                    let handled = panel.update(cx, |panel, cx| {
                        panel.intercept_keystroke(&event.keystroke, window, cx)
                    });
                    if handled {
                        cx.stop_propagation();
                    }
                }),
            ];

            let mut panel = Self {
                workspace: workspace_handle,
                project,
                focus_handle,
                output_editor,
                input_editor,
                state: ConsoleState::new(
                    serialized.show_variables.unwrap_or(true),
                    serialized.history,
                ),
                client: None,
                soft_wrap: false,
                scroll_to_end: true,
                position: serialized.dock.map_or(DockPosition::Bottom, Into::into),
                variables_scroll_handle: UniformListScrollHandle::new(),
                history_menu_handle: PopoverMenuHandle::default(),
                session_task: Task::ready(()),
                variables_task: Task::ready(()),
                pending_serialization: Task::ready(None),
                _subscriptions: subscriptions,
            };
            panel.apply_soft_wrap(cx);
            panel
        })
    }

    fn set_rust_language(project: &Entity<Project>, editor: &Entity<Editor>, cx: &mut App) {
        let Some(buffer) = editor.read(cx).buffer().read(cx).as_singleton() else {
            return;
        };
        let language = project
            .read(cx)
            .languages()
            .language_for_name(RUST_LANGUAGE_NAME);
        cx.spawn(async move |cx| {
            let language = language.await?;
            buffer.update(cx, |buffer, cx| buffer.set_language(Some(language), cx));
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    }

    pub fn state(&self) -> &ConsoleState {
        &self.state
    }

    fn serialization_key(workspace: &Workspace) -> Option<String> {
        workspace
            .database_id()
            .map(|id| i64::from(id).to_string())
            .or(workspace.session_id())
            .map(|id| format!("{REPL_PANEL_KEY}-{id:?}"))
    }

    fn serialize(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self
            .workspace
            .read_with(cx, |workspace, _| Self::serialization_key(workspace))
            .ok()
            .flatten()
        else {
            return;
        };
        let serialized = SerializedReplPanel {
            dock: Some(self.position.into()),
            show_variables: Some(self.state.show_variables()),
            history: self.state.history().entries().to_vec(),
        };
        let kvp = KeyValueStore::global(cx);
        self.pending_serialization = cx.background_spawn(
            async move {
                kvp.write_kvp(key, serde_json::to_string(&serialized)?)
                    .await?;
                anyhow::Ok(())
            }
            .log_err(),
        );
    }

    fn on_lsp_store_event(
        &mut self,
        event: &LspStoreEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let server_id = self.client.as_ref().map(RoverClient::server_id);
        if let LspStoreEvent::LanguageServerRemoved(removed) = event {
            if server_id == Some(*removed) {
                self.client = None;
                let chunks = self.state.server_stopped();
                self.append_output(chunks, window, cx);
                cx.notify();
            }
            return;
        }
        let Some((sender, ServerNotification::ConsoleOutput(output))) =
            parse_server_notification(event).and_then(|parsed| parsed.log_err())
        else {
            return;
        };
        if server_id != Some(sender) {
            return;
        }
        let update = self.state.handle_output(output);
        self.apply_update(update, window, cx);
    }

    fn apply_update(&mut self, update: OutputUpdate, window: &mut Window, cx: &mut Context<Self>) {
        self.append_output(update.chunks, window, cx);
        if update.refresh_variables {
            self.refresh_variables(cx);
        }
        cx.notify();
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.status() == &SessionStatus::Starting {
            return;
        }
        self.clear_output_log(cx);
        let Some(client) = RoverClient::for_project(&self.project, None, cx) else {
            self.state.start_failed(NO_SERVER_MESSAGE.to_string());
            cx.notify();
            return;
        };
        self.state.begin_start();
        let request = client.request::<ConsoleStart>(ConsoleStartParams::default(), cx);
        self.client = Some(client);
        self.session_task = cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(result) => {
                    let update = this.state.session_started(result);
                    this.apply_update(update, window, cx);
                }
                Err(error) => {
                    this.state.start_failed(format!("{error:#}"));
                    cx.notify();
                }
            })
            .ok();
        });
        cx.notify();
    }

    fn start_action(&mut self, _: &StartRustRepl, window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.is_running() {
            self.start(window, cx);
        }
    }

    fn restart(&mut self, _: &RestartRustRepl, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(client), Some(session_id)) = (
            self.client.clone(),
            self.state.session_id().map(str::to_string),
        ) else {
            self.start(window, cx);
            return;
        };
        if self.state.status() == &SessionStatus::Starting {
            return;
        }
        self.clear_output_log(cx);
        self.state.begin_start();
        let request = client.request::<ConsoleRestart>(ConsoleSessionParams { session_id }, cx);
        self.session_task = cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(result) => {
                    let update = this.state.session_restarted(result.session_id);
                    this.apply_update(update, window, cx);
                }
                Err(error) => {
                    this.state.start_failed(format!("{error:#}"));
                    cx.notify();
                }
            })
            .ok();
        });
        cx.notify();
    }

    fn stop(&mut self, _: &StopRustRepl, window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.is_running() {
            return;
        }
        let (Some(client), Some(session_id)) = (
            self.client.clone(),
            self.state.session_id().map(str::to_string),
        ) else {
            return;
        };
        let chunks = self.state.stop();
        self.append_output(chunks, window, cx);
        client
            .request::<ConsoleStop>(ConsoleSessionParams { session_id }, cx)
            .detach_and_log_err(cx);
        cx.notify();
    }

    fn execute(&mut self, _: &ExecuteRustRepl, window: &mut Window, cx: &mut Context<Self>) {
        let code = self.input_editor.read(cx).text(cx);
        match self.state.begin_execution(&code, true) {
            Ok(execution) => {
                self.input_editor
                    .update(cx, |editor, cx| editor.set_text("", window, cx));
                self.serialize(cx);
                self.send(execution, window, cx);
            }
            Err(error) => {
                if let Some(message) = error.message() {
                    let chunks = self.state.output.message(message);
                    self.append_output(chunks, window, cx);
                }
            }
        }
        cx.notify();
    }

    fn send(&mut self, execution: Execution, window: &mut Window, cx: &mut Context<Self>) {
        self.append_output(execution.chunks, window, cx);
        let Some(client) = self.client.clone() else {
            let chunks = self.state.execution_rejected();
            self.append_output(chunks, window, cx);
            return;
        };
        let request = client.request::<ConsoleEval>(
            ConsoleEvalParams {
                session_id: execution.session_id.clone(),
                code: execution.code,
            },
            cx,
        );
        let session_id = execution.session_id;
        cx.spawn_in(window, async move |this, cx| {
            let accepted = request
                .await
                .log_err()
                .is_some_and(|result| result.accepted);
            if accepted {
                return;
            }
            this.update_in(cx, |this, window, cx| {
                if this.state.session_id() == Some(session_id.as_str()) {
                    let chunks = this.state.execution_rejected();
                    this.append_output(chunks, window, cx);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn clear(&mut self, _: &ClearRustRepl, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_output_log(cx);
        if let Ok(execution) = self.state.begin_execution(CLEAR_COMMAND, false) {
            self.send(execution, window, cx);
        }
        cx.notify();
    }

    fn toggle_variables(
        &mut self,
        _: &ToggleRustReplVariables,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let show = !self.state.show_variables();
        if self.state.set_show_variables(show) {
            self.refresh_variables(cx);
        }
        self.serialize(cx);
        cx.notify();
    }

    fn toggle_soft_wrap(&mut self, cx: &mut Context<Self>) {
        self.soft_wrap = !self.soft_wrap;
        self.apply_soft_wrap(cx);
        cx.notify();
    }

    fn apply_soft_wrap(&mut self, cx: &mut Context<Self>) {
        let mode = if self.soft_wrap {
            SoftWrap::EditorWidth
        } else {
            SoftWrap::None
        };
        for editor in [&self.output_editor, &self.input_editor] {
            editor.update(cx, |editor, cx| editor.set_soft_wrap_mode(mode, cx));
        }
    }

    fn toggle_scroll_to_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_to_end = !self.scroll_to_end;
        if self.scroll_to_end {
            self.output_editor
                .update(cx, |editor, cx| editor.move_to_end(&MoveToEnd, window, cx));
        }
        cx.notify();
    }

    fn refresh_variables(&mut self, cx: &mut Context<Self>) {
        let (Some(client), Some(session_id)) = (
            self.client.clone(),
            self.state.session_id().map(str::to_string),
        ) else {
            return;
        };
        let request = client.request::<ConsoleVariables>(
            ConsoleSessionParams {
                session_id: session_id.clone(),
            },
            cx,
        );
        self.variables_task = cx.spawn(async move |this, cx| {
            let Some(result) = request.await.log_err() else {
                return;
            };
            this.update(cx, |this, cx| {
                this.state.set_variables(&session_id, result.items);
                cx.notify();
            })
            .ok();
        });
    }

    fn install_evcxr(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let template = TaskTemplate {
            label: format!("cargo install {EVCXR_CRATE}"),
            command: "cargo".to_string(),
            args: vec!["install".to_string(), EVCXR_CRATE.to_string()],
            ..TaskTemplate::default()
        };
        let Some(task) = template.resolve_task(REPL_PANEL_KEY, &TaskContext::default()) else {
            return;
        };
        let panel = cx.weak_entity();
        self.workspace
            .update(cx, |workspace, cx| {
                workspace.schedule_resolved_task_with_completion(
                    TaskSourceKind::UserInput,
                    task,
                    false,
                    move |result, cx| {
                        if result == ScheduledTaskResult::Success {
                            panel
                                .update_in(cx, |panel, window, cx| panel.start(window, cx))
                                .ok();
                        }
                    },
                    window,
                    cx,
                );
            })
            .log_err();
    }

    fn intercept_keystroke(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.input_editor.focus_handle(cx).is_focused(window) {
            return false;
        }
        let modifiers = &keystroke.modifiers;
        match keystroke.key.as_str() {
            "enter"
                if (modifiers.control || modifiers.platform)
                    && !modifiers.shift
                    && !modifiers.alt =>
            {
                self.execute(&ExecuteRustRepl, window, cx);
                true
            }
            "up" if !modifiers.modified() => self.navigate_history(true, window, cx),
            "down" if !modifiers.modified() => self.navigate_history(false, window, cx),
            _ => false,
        }
    }

    /// Replaces the input with a history entry when the caret is on its first line (going
    /// back) or its last line (going forward).
    fn navigate_history(
        &mut self,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let editor = self.input_editor.read(cx);
        if editor.context_menu_visible() {
            return false;
        }
        let snapshot = editor.buffer().read(cx).snapshot(cx);
        let selection = editor.selections.newest_anchor();
        let head = selection.head().to_point(&snapshot);
        if head != selection.tail().to_point(&snapshot) {
            return false;
        }
        let at_edge = if backwards {
            head.row == 0
        } else {
            head.row == snapshot.max_point().row
        };
        if !at_edge {
            return false;
        }
        let current = editor.text(cx);
        let history = self.state.history_mut();
        let entry = if backwards {
            history.previous(&current)
        } else {
            history.next()
        };
        let Some(text) = entry else {
            return false;
        };
        self.set_input(&text, backwards, window, cx);
        true
    }

    fn set_input(
        &mut self,
        text: &str,
        caret_on_first_line: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input_editor.update(cx, |editor, cx| {
            editor.set_text(text, window, cx);
            let snapshot = editor.buffer().read(cx).snapshot(cx);
            let caret = if caret_on_first_line {
                Point::new(0, snapshot.line_len(multi_buffer::MultiBufferRow(0)))
            } else {
                snapshot.max_point()
            };
            editor.change_selections(SelectionEffects::default(), window, cx, |selections| {
                selections.select_ranges([caret..caret])
            });
        });
    }

    fn insert_history_entry(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.state.history_mut().reset_navigation();
        self.set_input(text, false, window, cx);
        self.input_editor.focus_handle(cx).focus(window, cx);
    }

    fn append_output(
        &mut self,
        chunks: Vec<OutputChunk>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if chunks.iter().all(|chunk| chunk.text.is_empty()) {
            return;
        }
        let scroll_to_end = self.scroll_to_end;
        let styles = OutputKind::HIGHLIGHTED.map(|kind| (kind, kind.color(cx)));
        self.output_editor.update(cx, |editor, cx| {
            let Some(buffer) = editor.buffer().read(cx).as_singleton() else {
                return;
            };
            let mut ranges: Vec<(OutputKind, Range<usize>)> = Vec::new();
            buffer.update(cx, |buffer, cx| {
                let mut offset = buffer.len();
                let mut text = String::new();
                for chunk in &chunks {
                    ranges.push((chunk.kind, offset..offset + chunk.text.len()));
                    offset += chunk.text.len();
                    text.push_str(&chunk.text);
                }
                let end = buffer.len();
                buffer.edit([(end..end, text)], None, cx);
            });
            let snapshot = editor.buffer().read(cx).snapshot(cx);
            for (kind, color) in styles {
                let Some(color) = color else {
                    continue;
                };
                let kind_ranges = ranges
                    .iter()
                    .filter(|(chunk_kind, range)| *chunk_kind == kind && !range.is_empty())
                    .map(|(_, range)| {
                        snapshot.anchor_after(MultiBufferOffset(range.start))
                            ..snapshot.anchor_before(MultiBufferOffset(range.end))
                    })
                    .collect::<Vec<_>>();
                if !kind_ranges.is_empty() {
                    editor.highlight_text_key(
                        kind.highlight_key(),
                        kind_ranges,
                        HighlightStyle {
                            color: Some(color),
                            ..HighlightStyle::default()
                        },
                        true,
                        cx,
                    );
                }
            }
            if scroll_to_end {
                editor.move_to_end(&MoveToEnd, window, cx);
            }
        });
    }

    fn clear_output_log(&mut self, cx: &mut Context<Self>) {
        self.state.clear_output();
        self.output_editor.update(cx, |editor, cx| {
            if let Some(buffer) = editor.buffer().read(cx).as_singleton() {
                buffer.update(cx, |buffer, cx| buffer.set_text("", cx));
            }
            for kind in OutputKind::HIGHLIGHTED {
                editor.clear_highlights(kind.highlight_key(), cx);
            }
        });
    }

    fn completion_params(
        &self,
        code: String,
        position: lsp::Position,
    ) -> Option<(RoverClient, ConsoleCompleteParams)> {
        if !self.state.is_running() {
            return None;
        }
        Some((
            self.client.clone()?,
            ConsoleCompleteParams {
                session_id: self.state.session_id()?.to_string(),
                code,
                position,
            },
        ))
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let focus_handle = self.focus_handle.clone();
        let running = self.state.is_running();
        let executing = self.state.is_executing();
        let button =
            |id: &'static str, icon: IconName, title: &'static str, action: &dyn Action| {
                IconButton::new(id, icon)
                    .icon_size(IconSize::Small)
                    .tooltip(Tooltip::for_action_title_in(title, action, &focus_handle))
            };
        let toggle = |id: &'static str, icon: IconName, title: &'static str, selected: bool| {
            IconButton::new(id, icon)
                .icon_size(IconSize::Small)
                .toggle_state(selected)
                .tooltip(Tooltip::text(title))
        };
        let status = match self.state.status() {
            SessionStatus::NotStarted => "Not started",
            SessionStatus::Starting => "Starting…",
            SessionStatus::Running if executing => "Executing…",
            SessionStatus::Running => "Running",
            SessionStatus::Stopped => "Stopped",
            SessionStatus::EvcxrMissing => "evcxr is not installed",
            SessionStatus::Failed(_) => "Error",
        };
        let this = cx.weak_entity();

        h_flex()
            .px_1()
            .py_0p5()
            .gap_0p5()
            .border_b_1()
            .border_color(cx.theme().colors().border)
            .child(
                button(
                    "repl-execute",
                    IconName::PlayFilled,
                    "Execute (Ctrl+Enter)",
                    &ExecuteRustRepl,
                )
                .disabled(!running || executing)
                .on_click(
                    cx.listener(|this, _, window, cx| this.execute(&ExecuteRustRepl, window, cx)),
                ),
            )
            .child(
                button(
                    "repl-restart",
                    IconName::RotateCw,
                    "Restart Console",
                    &RestartRustRepl,
                )
                .on_click(
                    cx.listener(|this, _, window, cx| this.restart(&RestartRustRepl, window, cx)),
                ),
            )
            .child(
                button("repl-stop", IconName::Stop, "Stop Console", &StopRustRepl)
                    .disabled(!running)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.stop(&StopRustRepl, window, cx)),
                    ),
            )
            .child(
                button("repl-clear", IconName::Eraser, "Clear", &ClearRustRepl).on_click(
                    cx.listener(|this, _, window, cx| this.clear(&ClearRustRepl, window, cx)),
                ),
            )
            .child(div().w_px().h_4().mx_1().bg(cx.theme().colors().border))
            .child(
                toggle(
                    "repl-soft-wrap",
                    IconName::TextWrap,
                    "Soft-Wrap",
                    self.soft_wrap,
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_soft_wrap(cx))),
            )
            .child(
                toggle(
                    "repl-scroll-to-end",
                    IconName::ArrowDown,
                    "Scroll to the End",
                    self.scroll_to_end,
                )
                .on_click(cx.listener(|this, _, window, cx| this.toggle_scroll_to_end(window, cx))),
            )
            .child(
                PopoverMenu::new("repl-history")
                    .menu(move |window, cx| {
                        this.update(cx, |this, cx| this.build_history_menu(window, cx))
                            .ok()
                    })
                    .anchor(gpui::Anchor::TopLeft)
                    .with_handle(self.history_menu_handle.clone())
                    .trigger_with_tooltip(
                        IconButton::new("repl-history-button", IconName::HistoryRerun)
                            .icon_size(IconSize::Small),
                        Tooltip::text("Browse History"),
                    ),
            )
            .child(
                IconButton::new("repl-variables", IconName::Eye)
                    .icon_size(IconSize::Small)
                    .toggle_state(self.state.show_variables())
                    .tooltip(Tooltip::for_action_title_in(
                        "Show Variables",
                        &ToggleRustReplVariables,
                        &self.focus_handle,
                    ))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_variables(&ToggleRustReplVariables, window, cx)
                    })),
            )
            .child(div().flex_1())
            .child(
                Label::new(status)
                    .size(LabelSize::Small)
                    .color(Color::Muted),
            )
    }

    fn build_history_menu(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ContextMenu> {
        let entries: Vec<String> = self
            .state
            .history()
            .entries()
            .iter()
            .rev()
            .cloned()
            .collect();
        let panel = cx.weak_entity();
        ContextMenu::build(window, cx, move |mut menu, _, _| {
            if entries.is_empty() {
                return menu.label("No history");
            }
            for entry in entries {
                let mut lines = entry.lines();
                let first = lines.next().unwrap_or_default();
                let label = if lines.next().is_some() {
                    format!("{first} …")
                } else {
                    first.to_string()
                };
                let panel = panel.clone();
                menu = menu.entry(label, None, move |window, cx| {
                    panel
                        .update(cx, |panel, cx| {
                            panel.insert_history_entry(&entry, window, cx)
                        })
                        .ok();
                });
            }
            menu
        })
    }

    fn render_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        match self.state.status() {
            SessionStatus::EvcxrMissing => Some(
                Banner::new()
                    .severity(Severity::Error)
                    .child(
                        v_flex()
                            .child(Label::new(format!("{EVCXR_CRATE} is not installed")))
                            .child(
                                Label::new(format!(
                                    "Need at least {EVCXR_CRATE} {EVCXR_MIN_VERSION}"
                                ))
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                            ),
                    )
                    .action_slot(
                        Button::new("repl-install-evcxr", format!("Install {EVCXR_CRATE}"))
                            .label_size(LabelSize::Small)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.install_evcxr(window, cx)),
                            ),
                    )
                    .into_any_element(),
            ),
            SessionStatus::Failed(error) => Some(
                Banner::new()
                    .severity(Severity::Error)
                    .child(v_flex().child(Label::new("Can't start evcxr.")).children(
                        error.lines().map(|line| {
                            Label::new(line.to_string())
                                .size(LabelSize::Small)
                                .color(Color::Muted)
                        }),
                    ))
                    .action_slot(
                        Button::new("repl-retry", "Restart")
                            .label_size(LabelSize::Small)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.restart(&RestartRustRepl, window, cx)
                            })),
                    )
                    .into_any_element(),
            ),
            SessionStatus::NotStarted | SessionStatus::Stopped => Some(
                h_flex()
                    .px_2()
                    .py_1()
                    .gap_2()
                    .child(
                        Label::new(if self.state.status() == &SessionStatus::Stopped {
                            "The console is stopped."
                        } else {
                            "The console is not running."
                        })
                        .size(LabelSize::Small)
                        .color(Color::Muted),
                    )
                    .child(
                        Button::new("repl-start", "Start Console")
                            .label_size(LabelSize::Small)
                            .on_click(cx.listener(|this, _, window, cx| this.start(window, cx))),
                    )
                    .into_any_element(),
            ),
            SessionStatus::Starting | SessionStatus::Running => None,
        }
    }

    fn render_input(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .h(rems(6.))
            .flex_none()
            .items_start()
            .px_2()
            .pt_1()
            .gap_1()
            .border_t_1()
            .border_color(cx.theme().colors().border)
            .child(
                Label::new(PROMPT.trim_end())
                    .buffer_font(cx)
                    .color(Color::Accent),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .child(self.input_editor.clone()),
            )
    }

    fn render_variable(
        &self,
        ix: usize,
        entry: &VariableEntry,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = entry.path.clone();
        ListItem::new(("repl-variable", ix))
            .indent_level(entry.depth)
            .indent_step_size(px(12.))
            .spacing(ui::ListItemSpacing::Sparse)
            .toggle(entry.expandable.then_some(entry.expanded))
            .on_toggle(cx.listener(move |this, _, _, cx| {
                this.state.toggle_variable(&path);
                cx.notify();
            }))
            .start_slot(
                Icon::new(variable_icon(&entry.kind))
                    .size(IconSize::Small)
                    .color(Color::Muted),
            )
            .tooltip(Tooltip::text(entry.kind.clone()))
            .child(
                h_flex()
                    .gap_1()
                    .min_w_0()
                    .child(Label::new(entry.name.clone()).buffer_font(cx))
                    .children(entry.detail.clone().map(|detail| {
                        Label::new(detail)
                            .buffer_font(cx)
                            .color(Color::Muted)
                            .truncate()
                    })),
            )
            .into_any_element()
    }

    fn render_variables(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tree = self.state.variables();
        let content = if tree.is_empty() {
            v_flex()
                .flex_1()
                .p_4()
                .items_center()
                .child(Label::new(NO_VARIABLES_TEXT).color(Color::Muted))
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_h_0()
                .child(
                    uniform_list(
                        "repl-variables",
                        tree.entries().len(),
                        cx.processor(|this, range: Range<usize>, _, cx| {
                            let entries = this.state.variables().entries()[range.clone()].to_vec();
                            range
                                .zip(entries)
                                .map(|(ix, entry)| this.render_variable(ix, &entry, cx))
                                .collect()
                        }),
                    )
                    .size_full()
                    .track_scroll(&self.variables_scroll_handle),
                )
                .vertical_scrollbar_for(&self.variables_scroll_handle, window, cx)
                .into_any_element()
        };
        v_flex()
            .h_full()
            .w(relative(1. / 3.))
            .border_l_1()
            .border_color(cx.theme().colors().border)
            .child(
                h_flex()
                    .px_2()
                    .py_0p5()
                    .border_b_1()
                    .border_color(cx.theme().colors().border)
                    .child(Label::new("Variables").size(LabelSize::Small))
                    .child(div().flex_1())
                    .child(
                        IconButton::new("repl-hide-variables", IconName::Close)
                            .icon_size(IconSize::Small)
                            .tooltip(Tooltip::text("Hide Variables"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_variables(&ToggleRustReplVariables, window, cx)
                            })),
                    ),
            )
            .child(content)
    }
}

fn configure_console_editor(editor: &mut Editor, window: &mut Window, cx: &mut Context<Editor>) {
    editor.set_show_gutter(false, cx);
    editor.set_show_runnables(false, cx);
    editor.set_show_bookmarks(false, cx);
    editor.set_show_breakpoints(false, cx);
    editor.set_show_code_actions(false, cx);
    editor.set_show_line_numbers(false, cx);
    editor.set_show_git_diff_gutter(false, cx);
    editor.set_show_wrap_guides(false, cx);
    editor.set_show_indent_guides(false, cx);
    editor.set_show_edit_predictions(Some(false), window, cx);
    editor.set_use_modal_editing(false);
}

impl Focusable for RustReplPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EventEmitter<PanelEvent> for RustReplPanel {}

impl Panel for RustReplPanel {
    fn persistent_name() -> &'static str {
        "Rust REPL Panel"
    }

    fn panel_key() -> &'static str {
        REPL_PANEL_KEY
    }

    fn position(&self, _: &Window, _: &App) -> DockPosition {
        self.position
    }

    fn position_is_valid(&self, _: DockPosition) -> bool {
        true
    }

    fn set_position(&mut self, position: DockPosition, _: &mut Window, cx: &mut Context<Self>) {
        self.position = position;
        self.serialize(cx);
        cx.notify();
    }

    fn default_size(&self, _: &Window, _: &App) -> Pixels {
        px(300.)
    }

    fn icon(&self, _: &Window, _: &App) -> Option<IconName> {
        Some(IconName::ReplNeutral)
    }

    fn icon_tooltip(&self, _: &Window, _: &App) -> Option<&'static str> {
        Some("Rust REPL")
    }

    fn toggle_action(&self) -> Box<dyn Action> {
        Box::new(ToggleRustReplPanel)
    }

    fn set_active(&mut self, active: bool, window: &mut Window, cx: &mut Context<Self>) {
        if active && self.state.status() == &SessionStatus::NotStarted {
            self.start(window, cx);
        }
    }

    fn activation_priority(&self) -> u32 {
        9
    }
}

impl Render for RustReplPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut key_context = KeyContext::new_with_defaults(cx.platform_info().os);
        key_context.add(REPL_PANEL_KEY);

        let console = v_flex()
            .h_full()
            .flex_1()
            .min_w_0()
            .child(self.render_toolbar(cx))
            .children(self.render_banner(cx))
            .child(div().flex_1().min_h_0().child(self.output_editor.clone()))
            .child(self.render_input(cx));

        h_flex()
            .id("rust-repl-panel")
            .key_context(key_context)
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(cx.theme().colors().panel_background)
            .on_action(cx.listener(Self::start_action))
            .on_action(cx.listener(Self::execute))
            .on_action(cx.listener(Self::restart))
            .on_action(cx.listener(Self::stop))
            .on_action(cx.listener(Self::clear))
            .on_action(cx.listener(Self::toggle_variables))
            .child(console)
            .when(self.state.show_variables(), |this| {
                this.child(self.render_variables(window, cx))
            })
    }
}

/// Completes the console input with `rover/console/complete`, in the context of the commands
/// executed so far.
struct ReplCompletionProvider(WeakEntity<RustReplPanel>);

impl CompletionProvider for ReplCompletionProvider {
    fn completions(
        &self,
        buffer: &Entity<Buffer>,
        buffer_position: text::Anchor,
        _: editor::CompletionContext,
        _: &mut Window,
        cx: &mut Context<Editor>,
    ) -> Task<Result<Vec<CompletionResponse>>> {
        let snapshot = buffer.read(cx).snapshot();
        let position = point_to_lsp(buffer_position.to_point_utf16(&snapshot));
        let Some((client, params)) = self
            .0
            .read_with(cx, |panel, _| {
                panel.completion_params(snapshot.text(), position)
            })
            .ok()
            .flatten()
        else {
            return Task::ready(Ok(Vec::new()));
        };
        let request = client.request::<ConsoleComplete>(params, cx);
        cx.background_spawn(async move {
            let list = request.await?;
            let word_range = word_range_before(&snapshot, buffer_position);
            let completions = list
                .items
                .into_iter()
                .map(|item| completion_from_lsp(item, &snapshot, &word_range))
                .collect();
            Ok(vec![CompletionResponse {
                completions,
                display_options: CompletionDisplayOptions::default(),
                is_incomplete: list.is_incomplete,
            }])
        })
    }

    fn resolve_completions(
        &self,
        _: Entity<Buffer>,
        _: Vec<usize>,
        _: Rc<RefCell<Box<[Completion]>>>,
        _: &mut Context<Editor>,
    ) -> Task<Result<bool>> {
        Task::ready(Ok(false))
    }

    fn is_completion_trigger(
        &self,
        buffer: &Entity<Buffer>,
        position: language::Anchor,
        text: &str,
        trigger_in_words: bool,
        cx: &mut Context<Editor>,
    ) -> bool {
        let Some(char) = text.chars().last() else {
            return false;
        };
        if matches!(char, '.' | ':') {
            return true;
        }
        let classifier = buffer
            .read(cx)
            .snapshot()
            .char_classifier_at(position)
            .scope_context(Some(CharScopeContext::Completion));
        trigger_in_words && classifier.is_word(char)
    }
}

/// The identifier that ends at `position`, replaced by completions without a text edit.
fn word_range_before(snapshot: &BufferSnapshot, position: text::Anchor) -> Range<text::Anchor> {
    let end = position.to_offset(snapshot);
    let word_len: usize = snapshot
        .reversed_chars_at(end)
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .map(char::len_utf8)
        .sum();
    snapshot.anchor_before(end - word_len)..snapshot.anchor_after(end)
}

fn completion_from_lsp(
    item: CompletionItem,
    snapshot: &BufferSnapshot,
    word_range: &Range<text::Anchor>,
) -> Completion {
    let to_anchors = |range: lsp::Range| {
        let start = snapshot.clip_point_utf16(point_from_lsp(range.start), Bias::Left);
        let end = snapshot.clip_point_utf16(point_from_lsp(range.end), Bias::Left);
        snapshot.anchor_before(start)..snapshot.anchor_after(end)
    };
    let (replace_range, new_text) = match item.text_edit {
        Some(CompletionTextEdit::Edit(edit)) => (to_anchors(edit.range), edit.new_text),
        Some(CompletionTextEdit::InsertAndReplace(edit)) => {
            (to_anchors(edit.replace), edit.new_text)
        }
        None => (
            word_range.clone(),
            item.insert_text.unwrap_or_else(|| item.label.clone()),
        ),
    };
    let new_text = if item.insert_text_format == Some(InsertTextFormat::SNIPPET) {
        snippet_text(&new_text)
    } else {
        new_text
    };
    let documentation = match (item.detail, item.documentation) {
        (_, Some(Documentation::MarkupContent(markup)))
            if markup.kind == lsp::MarkupKind::Markdown =>
        {
            Some(CompletionDocumentation::MultiLineMarkdown(
                markup.value.into(),
            ))
        }
        (_, Some(Documentation::MarkupContent(markup))) => Some(
            CompletionDocumentation::MultiLinePlainText(markup.value.into()),
        ),
        (_, Some(Documentation::String(text))) => {
            Some(CompletionDocumentation::MultiLinePlainText(text.into()))
        }
        (Some(detail), None) => Some(CompletionDocumentation::SingleLine(detail.into())),
        (None, None) => None,
    };
    Completion {
        replace_range,
        new_text,
        label: CodeLabel::plain(item.label, item.filter_text.as_deref()),
        documentation,
        source: CompletionSource::Custom,
        icon_path: None,
        icon_color: None,
        match_start: None,
        snippet_deduplication_key: None,
        insert_text_mode: None,
        confirm: None,
        group: None,
    }
}

/// The text a snippet inserts, with its placeholders filled with their defaults.
pub fn snippet_text(snippet: &str) -> String {
    let mut text = String::with_capacity(snippet.len());
    expand_snippet(&mut snippet.chars().peekable(), &mut text, false);
    text
}

fn expand_snippet(chars: &mut Peekable<Chars<'_>>, text: &mut String, nested: bool) {
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next_if(|c| matches!(c, '$' | '}' | '\\')) {
                Some(escaped) => text.push(escaped),
                None => text.push('\\'),
            },
            '}' if nested => return,
            '$' if chars.peek().is_some_and(char::is_ascii_digit) => {
                while chars.next_if(char::is_ascii_digit).is_some() {}
            }
            '$' if chars.next_if_eq(&'{').is_some() => {
                while chars.next_if(char::is_ascii_digit).is_some() {}
                match chars.next() {
                    Some(':') => expand_snippet(chars, text, true),
                    Some('|') => {
                        let mut first = true;
                        while let Some(c) = chars.next() {
                            match c {
                                '\\' => {
                                    if let Some(escaped) = chars.next()
                                        && first
                                    {
                                        text.push(escaped);
                                    }
                                }
                                ',' => first = false,
                                '|' => {
                                    chars.next_if_eq(&'}');
                                    break;
                                }
                                _ if first => text.push(c),
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => text.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::ExecutionFinished;

    fn chunk(kind: OutputKind, text: &str) -> OutputChunk {
        OutputChunk::new(kind, text)
    }

    fn output(session_id: &str, stream: ConsoleStream, text: &str) -> ConsoleOutputParams {
        ConsoleOutputParams {
            session_id: session_id.to_string(),
            stream,
            text: text.to_string(),
            execution_finished: None,
        }
    }

    fn finished(session_id: &str, success: bool) -> ConsoleOutputParams {
        ConsoleOutputParams {
            execution_finished: Some(ExecutionFinished { success }),
            ..output(session_id, ConsoleStream::System, "")
        }
    }

    fn running(session_id: &str) -> ConsoleState {
        let mut state = ConsoleState::default();
        state.begin_start();
        state.session_started(ConsoleStartResult {
            session_id: session_id.to_string(),
            evcxr_installed: true,
            error: None,
        });
        state
    }

    fn variable(
        name: &str,
        kind: &str,
        type_text: &str,
        children: Vec<ConsoleVariable>,
    ) -> ConsoleVariable {
        ConsoleVariable {
            name: name.to_string(),
            kind: kind.to_string(),
            detail: name.to_string(),
            type_text: type_text.to_string(),
            children,
        }
    }

    #[test]
    fn buffers_output_streams_by_line() {
        let mut buffer = OutputBuffer::default();
        assert_eq!(buffer.push(ConsoleStream::Stdout, "Hel"), vec![]);
        assert_eq!(
            buffer.push(ConsoleStream::Stderr, "warning\r\nnote"),
            vec![chunk(OutputKind::Stderr, "warning\n")]
        );
        assert_eq!(
            buffer.push(ConsoleStream::Stdout, "lo\nwor"),
            vec![chunk(OutputKind::Stdout, "Hello\n")]
        );
        assert_eq!(
            buffer.flush(),
            vec![
                chunk(OutputKind::Stdout, "wor"),
                chunk(OutputKind::Stderr, "note"),
            ]
        );
        assert_eq!(buffer.flush(), vec![]);
        assert_eq!(
            buffer.echo("let x = 1;\nx"),
            vec![
                chunk(OutputKind::Stdout, "\n"),
                chunk(OutputKind::Prompt, PROMPT),
                chunk(OutputKind::Input, "let x = 1;\n"),
                chunk(OutputKind::Prompt, INDENT_PROMPT),
                chunk(OutputKind::Input, "x\n"),
            ]
        );
        assert_eq!(
            buffer.message("Console is not enabled."),
            vec![chunk(OutputKind::System, "Console is not enabled.\n")]
        );
    }

    #[test]
    fn flushes_output_when_execution_finishes() {
        let mut state = running("c1");
        state.begin_execution("print!(\"a\")", true).unwrap();
        assert_eq!(
            state.handle_output(output("c1", ConsoleStream::Stdout, "a")),
            OutputUpdate::default()
        );
        let update = state.handle_output(finished("c1", true));
        assert_eq!(update.chunks, vec![chunk(OutputKind::Stdout, "a")]);
        assert!(!state.is_executing());

        let echo = state.begin_execution("1", true).unwrap().chunks;
        assert_eq!(echo[0], chunk(OutputKind::Stdout, "\n"));
    }

    #[test]
    fn replays_output_that_arrives_before_the_session_is_known() {
        let mut state = ConsoleState::default();
        state.begin_start();
        assert_eq!(
            state.handle_output(output("c2", ConsoleStream::System, "Can't start evcxr.\n")),
            OutputUpdate::default()
        );
        let update = state.session_restarted("c2".to_string());
        assert_eq!(
            update.chunks,
            vec![chunk(OutputKind::System, "Can't start evcxr.\n")]
        );
        assert_eq!(state.status(), &SessionStatus::Running);

        assert_eq!(
            state.handle_output(output("c1", ConsoleStream::Stdout, "stale\n")),
            OutputUpdate::default()
        );
    }

    #[test]
    fn reports_missing_evcxr_and_start_errors() {
        let mut state = ConsoleState::default();
        state.begin_start();
        state.session_started(ConsoleStartResult {
            session_id: "c1".to_string(),
            evcxr_installed: false,
            error: Some("Evcxr executable not found".to_string()),
        });
        assert_eq!(state.status(), &SessionStatus::EvcxrMissing);
        assert_eq!(state.session_id(), None);
        assert_eq!(
            state.begin_execution("1", true),
            Err(ExecuteError::NotEnabled)
        );

        state.begin_start();
        state.session_started(ConsoleStartResult {
            session_id: "c2".to_string(),
            evcxr_installed: true,
            error: Some("No cargo project".to_string()),
        });
        assert_eq!(
            state.status(),
            &SessionStatus::Failed("No cargo project".to_string())
        );
    }

    #[test]
    fn guards_executions() {
        let mut state = running("c1");
        assert_eq!(
            state.begin_execution("  \n", true),
            Err(ExecuteError::Empty)
        );
        let execution = state.begin_execution("let x = 1;\n", true).unwrap();
        assert_eq!(execution.session_id, "c1");
        assert_eq!(execution.code, "let x = 1;\n");
        assert_eq!(
            execution.chunks,
            vec![
                chunk(OutputKind::Prompt, PROMPT),
                chunk(OutputKind::Input, "let x = 1;\n"),
            ]
        );
        assert_eq!(state.begin_execution("x", true), Err(ExecuteError::Busy));
        assert_eq!(
            state.execution_rejected(),
            vec![chunk(OutputKind::System, "Console is not enabled.\n")]
        );
        assert!(state.begin_execution("x", true).is_ok());

        state.stop();
        assert_eq!(state.status(), &SessionStatus::Stopped);
        assert_eq!(
            state.begin_execution("x", true),
            Err(ExecuteError::NotEnabled)
        );
        assert_eq!(state.history().entries(), ["let x = 1;", "x"]);
    }

    #[test]
    fn navigates_command_history() {
        let mut history = CommandHistory::default();
        assert_eq!(history.previous("draft"), None);
        history.add("let a = 1;");
        history.add("   ");
        history.add("fn f() {\n    1\n}");
        history.add("a + 1");
        history.add("let a = 1;\n");
        assert_eq!(
            history.entries(),
            ["fn f() {\n    1\n}", "a + 1", "let a = 1;"]
        );

        assert_eq!(history.next(), None);
        assert_eq!(history.previous("dra").as_deref(), Some("let a = 1;"));
        assert_eq!(history.previous("let a = 1;").as_deref(), Some("a + 1"));
        assert_eq!(
            history.previous("a + 1").as_deref(),
            Some("fn f() {\n    1\n}")
        );
        assert_eq!(history.previous("fn f() {\n    1\n}"), None);
        assert_eq!(history.next().as_deref(), Some("a + 1"));
        assert_eq!(history.next().as_deref(), Some("let a = 1;"));
        assert_eq!(history.next().as_deref(), Some("dra"));
        assert_eq!(history.next(), None);

        history.previous("x");
        history.add("b");
        assert_eq!(history.next(), None);
        assert_eq!(history.previous("").as_deref(), Some("b"));
    }

    #[test]
    fn limits_command_history() {
        let history =
            CommandHistory::new((0..MAX_HISTORY_LEN + 5).map(|i| i.to_string()).collect());
        assert_eq!(history.entries().len(), MAX_HISTORY_LEN);
        assert_eq!(history.entries()[0], "5");
    }

    #[test]
    fn clear_command_clears_declarations() {
        let mut state = running("c1");
        state.set_variables("c1", vec![variable("x", "variable", "i32", vec![])]);
        assert!(!state.variables().is_empty());

        let execution = state.begin_execution(CLEAR_COMMAND, false).unwrap();
        assert_eq!(execution.code, ":clear");
        assert_eq!(execution.chunks, vec![]);
        assert!(state.variables().is_empty());
        assert!(state.history().entries().is_empty());
        assert!(state.is_executing());
        assert!(state.handle_output(finished("c1", true)).refresh_variables);

        state.set_variables("c1", vec![variable("y", "variable", "i32", vec![])]);
        let execution = state.begin_execution(" :clear \n", true).unwrap();
        assert_eq!(execution.chunks.len(), 2);
        assert!(state.variables().is_empty());
        assert_eq!(state.history().entries(), [":clear"]);

        let mut buffer = OutputBuffer::default();
        buffer.push(ConsoleStream::Stdout, "partial");
        buffer.clear();
        assert_eq!(buffer.flush(), vec![]);
        assert_eq!(buffer.echo("1")[0], chunk(OutputKind::Prompt, PROMPT));
    }

    #[test]
    fn refreshes_variables_after_successful_executions() {
        let mut state = running("c1");
        state.begin_execution("let x = 1;", true).unwrap();
        assert!(!state.handle_output(finished("c1", false)).refresh_variables);

        state.begin_execution("let x = 1;", true).unwrap();
        assert!(
            !state
                .handle_output(output("c1", ConsoleStream::Stdout, "1\n"))
                .refresh_variables
        );
        assert!(!state.handle_output(finished("c2", true)).refresh_variables);
        assert!(state.is_executing());
        assert!(state.handle_output(finished("c1", true)).refresh_variables);

        assert!(!state.set_show_variables(false));
        state.begin_execution("let y = 2;", true).unwrap();
        assert!(!state.handle_output(finished("c1", true)).refresh_variables);
        assert!(state.set_show_variables(true));
        assert!(!state.set_show_variables(true));

        state.set_variables("c2", vec![variable("z", "variable", "i32", vec![])]);
        assert!(state.variables().is_empty());
        state.set_variables("c1", vec![variable("x", "variable", "i32", vec![])]);
        assert_eq!(state.variables().entries().len(), 1);

        state.set_show_variables(false);
        state.stop();
        assert!(!state.set_show_variables(true));

        state.begin_start();
        assert!(state.variables().is_empty());
    }

    #[test]
    fn flattens_variables_tree() {
        let mut tree = VariablesTree::default();
        tree.set_items(vec![
            variable(
                "p",
                "variable",
                "Point",
                vec![variable("x", "field", "i32", vec![])],
            ),
            ConsoleVariable {
                name: "add".to_string(),
                kind: "function".to_string(),
                detail: "fn add(a: i32, b: i32) -> i32".to_string(),
                type_text: String::new(),
                children: vec![],
            },
            variable("Point", "struct", "", vec![]),
        ]);
        let render = |tree: &VariablesTree| {
            tree.entries()
                .iter()
                .map(|entry| {
                    format!(
                        "{}{} {}{}{}",
                        "  ".repeat(entry.depth),
                        entry.kind,
                        entry.name,
                        entry
                            .detail
                            .as_deref()
                            .map(|d| format!(" {d}"))
                            .unwrap_or_default(),
                        match (entry.expandable, entry.expanded) {
                            (false, _) => "",
                            (true, false) => " [+]",
                            (true, true) => " [-]",
                        }
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            render(&tree),
            [
                "variable p : Point [+]",
                "function add fn add(a: i32, b: i32) -> i32",
                "struct Point",
            ]
        );
        tree.toggle_expanded(&["p".to_string()]);
        assert_eq!(
            render(&tree),
            [
                "variable p : Point [-]",
                "  field x : i32",
                "function add fn add(a: i32, b: i32) -> i32",
                "struct Point",
            ]
        );
        tree.set_items(vec![variable(
            "p",
            "variable",
            "Point",
            vec![variable("y", "field", "i32", vec![])],
        )]);
        assert_eq!(render(&tree), ["variable p : Point [-]", "  field y : i32"]);
        tree.clear();
        assert!(tree.entries().is_empty());
    }

    #[test]
    fn expands_snippets() {
        assert_eq!(snippet_text("foo($0)"), "foo()");
        assert_eq!(snippet_text("foo(${1:a}, ${2:b})$0"), "foo(a, b)");
        assert_eq!(snippet_text("if ${1:x == {y\\}} {$0}"), "if x == {y} {}");
        assert_eq!(snippet_text("${1|one,two|}"), "one");
        assert_eq!(snippet_text("\\$1 costs \\\\ ${}"), "$1 costs \\ ");
        assert_eq!(snippet_text("plain"), "plain");
    }
}
