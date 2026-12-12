//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/console/RsConsoleRunner.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/console/RsConsoleView.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/console/RsConsoleActions.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/console/RsConsoleExecuteActionHandler.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/console/RsConsoleOptions.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/console/RunRustConsoleAction.kt
//!
//! The Evcxr Rust REPL console panel.

mod completion;
mod render;
mod state;

use std::{ops::Range, rc::Rc};

use anyhow::{Context as _, Result};
use db::kvp::KeyValueStore;
use editor::{Editor, MultiBufferOffset, SelectionEffects, ToPoint as _, actions::MoveToEnd};
use gpui::{
    Action, AsyncWindowContext, Entity, EventEmitter, FocusHandle, Focusable, HighlightStyle,
    Keystroke, Subscription, Task, UniformListScrollHandle, WeakEntity,
};
use language::language_settings::SoftWrap;
use project::{Project, TaskSourceKind, lsp_store::LspStoreEvent};
use serde::{Deserialize, Serialize};
use task::{TaskContext, TaskTemplate};
use text::Point;
use ui::{ContextMenu, PopoverMenuHandle, prelude::*};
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
        ConsoleCompleteParams, ConsoleEval, ConsoleEvalParams, ConsoleRestart,
        ConsoleSessionParams, ConsoleStart, ConsoleStartParams, ConsoleStop, ConsoleVariables,
    },
};

pub use completion::snippet_text;
pub use state::*;

use completion::ReplCompletionProvider;

const REPL_PANEL_KEY: &str = "RustReplPanel";
const RUST_LANGUAGE_NAME: &str = "Rust";
const PLACEHOLDER: &str = "Ctrl+Enter to execute";
const NO_SERVER_MESSAGE: &str = "The rover language server is not running.";
const EVCXR_CRATE: &str = "evcxr_repl";
const CLEAR_COMMAND: &str = ":clear";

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
