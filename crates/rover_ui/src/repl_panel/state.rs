//! The state of the console session, independent of its presentation.

use anyhow::Result;
use collections::HashSet;
use editor::HighlightKey;
use gpui::Hsla;
use ui::prelude::*;

use super::{CLEAR_COMMAND, NO_SERVER_MESSAGE};
use crate::protocol::{ConsoleOutputParams, ConsoleStartResult, ConsoleStream, ConsoleVariable};

pub const PROMPT: &str = ">> ";
pub const INDENT_PROMPT: &str = ".. ";
const NOT_ENABLED_MESSAGE: &str = "Console is not enabled.";
const BUSY_MESSAGE: &str = "Previous command is still running. Please wait or stop the console.";
const MAX_HISTORY_LEN: usize = 300;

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
    pub(super) const HIGHLIGHTED: [OutputKind; 3] =
        [OutputKind::Stderr, OutputKind::System, OutputKind::Prompt];

    pub(super) fn highlight_key(self) -> HighlightKey {
        HighlightKey::ConsoleAnsiHighlight(self as usize)
    }

    pub(super) fn color(self, cx: &App) -> Option<Hsla> {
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

pub(super) fn variable_icon(kind: &str) -> IconName {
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
    pub(super) output: OutputBuffer,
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
}
