//! Macro expansion preview modal and actions.
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/macroExpansion/RsShowMacroExpansionActions.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/macroExpansion/MacroExpansionViewUtils.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/macroExpansion/RsShowMacroExpansionGroup.kt

use std::sync::Arc;

use editor::{Editor, EditorMode};
use gpui::{
    App, ClipboardItem, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Task,
    WeakEntity, Window,
};
use language::{Buffer, Capability, Language};
use lsp::{Position, TextDocumentIdentifier};
use multi_buffer::MultiBuffer;
use ui::{Modal, ModalFooter, ModalHeader, Section, prelude::*};
use workspace::{ModalView, Workspace};

use crate::{
    RoverClient,
    actions::{ShowRecursiveMacroExpansion, ShowSingleStepMacroExpansion},
    editor_actions::{BufferSelection, show_error_toast},
    protocol::{self, ExpandMacroParams, MacroExpansion},
};

pub fn init(cx: &mut App) {
    cx.observe_new(|editor: &mut Editor, _, cx| {
        if !editor.mode().is_full() {
            return;
        }
        let handle = cx.entity().downgrade();
        editor
            .register_action({
                let handle = handle.clone();
                move |_: &ShowRecursiveMacroExpansion, window, cx| {
                    show_macro_expansion(&handle, ExpansionMode::Recursive, window, cx)
                }
            })
            .detach();
        editor
            .register_action(move |_: &ShowSingleStepMacroExpansion, window, cx| {
                show_macro_expansion(&handle, ExpansionMode::SingleStep(1), window, cx)
            })
            .detach();
    })
    .detach();
}

/// How far the macro under the caret is expanded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExpansionMode {
    Recursive,
    /// Expands the given number of levels of nested macro calls.
    SingleStep(u32),
}

impl ExpansionMode {
    pub fn is_recursive(self) -> bool {
        self == Self::Recursive
    }

    fn step(self) -> Option<u32> {
        match self {
            Self::Recursive => None,
            Self::SingleStep(step) => Some(step),
        }
    }
}

/// The macro call a preview was requested for.
#[derive(Clone)]
pub struct MacroTarget {
    client: RoverClient,
    text_document: TextDocumentIdentifier,
    position: Position,
    language: Option<Arc<Language>>,
}

impl MacroTarget {
    pub fn params(&self, mode: ExpansionMode) -> ExpandMacroParams {
        ExpandMacroParams {
            text_document: self.text_document.clone(),
            position: self.position,
            recursive: mode.is_recursive(),
            step: mode.step(),
        }
    }

    fn expand(
        &self,
        mode: ExpansionMode,
        cx: &App,
    ) -> Task<anyhow::Result<Option<MacroExpansion>>> {
        self.client
            .request::<protocol::ExpandMacro>(self.params(mode), cx)
    }
}

/// The message shown instead of the preview when the macro cannot be expanded.
pub fn expansion_error_message(error: &str) -> String {
    format!("Failed to expand the macro: {error}")
}

/// The expansion shown by the preview together with the mode it was produced in.
#[derive(Clone, Debug, PartialEq)]
pub struct ExpansionState {
    pub mode: ExpansionMode,
    pub expansion: MacroExpansion,
}

impl ExpansionState {
    pub fn can_expand_next_step(&self) -> bool {
        !self.mode.is_recursive() && self.expansion.can_expand_further
    }

    pub fn can_expand_recursively(&self) -> bool {
        !self.mode.is_recursive()
    }

    /// The mode that expands one more level than the current one.
    pub fn next_step(&self) -> Option<ExpansionMode> {
        match self.mode {
            ExpansionMode::SingleStep(step) if self.can_expand_next_step() => {
                Some(ExpansionMode::SingleStep(step + 1))
            }
            _ => None,
        }
    }

    /// The state for the result of an `rover/expandMacro` request made in `mode`, or the message
    /// to report if the macro could not be expanded.
    pub fn from_result(
        mode: ExpansionMode,
        result: Option<MacroExpansion>,
    ) -> Result<Self, String> {
        let expansion = result.ok_or_else(|| expansion_error_message("no macro at the caret"))?;
        if let Some(error) = &expansion.error {
            return Err(expansion_error_message(error));
        }
        Ok(Self { mode, expansion })
    }

    /// Replaces the shown expansion with the result of a request made in `mode`. Failed results
    /// leave the state untouched.
    pub fn apply(
        &mut self,
        mode: ExpansionMode,
        result: Option<MacroExpansion>,
    ) -> Result<(), String> {
        *self = Self::from_result(mode, result)?;
        Ok(())
    }
}

fn show_macro_expansion(
    editor: &WeakEntity<Editor>,
    mode: ExpansionMode,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(editor) = editor.upgrade() else {
        return;
    };
    let Some(workspace) = editor.read(cx).workspace() else {
        return;
    };
    let Some(selection) = BufferSelection::of(editor.read(cx), cx) else {
        return;
    };
    let target = MacroTarget {
        text_document: selection.text_document(),
        position: selection.position(),
        language: selection.buffer.read(cx).language().cloned(),
        client: selection.client,
    };
    let request = target.expand(mode, cx);
    let workspace = workspace.downgrade();
    window
        .spawn(cx, async move |cx| {
            let result = request.await?;
            cx.update(|window, cx| {
                let state = match ExpansionState::from_result(mode, result) {
                    Ok(state) => state,
                    Err(message) => {
                        show_error_toast::<MacroExpansionModal>(&workspace, message, cx);
                        return;
                    }
                };
                if state.expansion.expansion.is_empty() {
                    return;
                }
                workspace
                    .update(cx, |workspace, cx| {
                        let handle = cx.entity().downgrade();
                        workspace.toggle_modal(window, cx, |window, cx| {
                            MacroExpansionModal::new(handle, target, state, window, cx)
                        })
                    })
                    .ok();
            })?;
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
}

/// Shows the expansion of a macro in a read-only Rust editor.
pub struct MacroExpansionModal {
    workspace: WeakEntity<Workspace>,
    target: MacroTarget,
    state: ExpansionState,
    buffer: Entity<Buffer>,
    editor: Entity<Editor>,
    pending: Option<Task<()>>,
}

impl MacroExpansionModal {
    fn new(
        workspace: WeakEntity<Workspace>,
        target: MacroTarget,
        state: ExpansionState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let language_registry = target.client.project().read(cx).languages().clone();
        let buffer = cx.new(|cx| {
            let mut buffer = Buffer::local(state.expansion.expansion.clone(), cx);
            buffer.set_language_registry(language_registry);
            buffer.set_language(target.language.clone(), cx);
            buffer.set_capability(Capability::ReadOnly, cx);
            buffer
        });
        let multi_buffer = cx.new(|cx| MultiBuffer::singleton(buffer.clone(), cx));
        let editor = cx.new(|cx| {
            let mut editor = Editor::new(
                EditorMode::AutoHeight {
                    min_lines: 1,
                    max_lines: Some(30),
                },
                multi_buffer,
                None,
                window,
                cx,
            );
            editor.set_read_only(true);
            editor.set_show_gutter(false, cx);
            editor.set_show_line_numbers(false, cx);
            editor.set_show_indent_guides(false, cx);
            editor.set_show_wrap_guides(false, cx);
            editor.set_show_code_actions(false, cx);
            editor.set_show_runnables(false, cx);
            editor.set_show_breakpoints(false, cx);
            editor.set_show_git_diff_gutter(false, cx);
            editor
        });
        Self {
            workspace,
            target,
            state,
            buffer,
            editor,
            pending: None,
        }
    }

    pub fn state(&self) -> &ExpansionState {
        &self.state
    }

    fn request(&mut self, mode: ExpansionMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            return;
        }
        let request = self.target.expand(mode, cx);
        self.pending = Some(cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            this.update(cx, |this, cx| {
                this.pending = None;
                let applied = match result {
                    Ok(result) => this.state.apply(mode, result),
                    Err(error) => Err(expansion_error_message(&format!("{error:#}"))),
                };
                match applied {
                    Ok(()) => {
                        let text = this.state.expansion.expansion.clone();
                        this.buffer
                            .update(cx, |buffer, cx| buffer.set_text(text, cx));
                    }
                    Err(message) => {
                        show_error_toast::<Self>(&this.workspace, message, cx);
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn expand_next_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(mode) = self.state.next_step() {
            self.request(mode, window, cx);
        }
    }

    fn expand_recursively(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.can_expand_recursively() {
            self.request(ExpansionMode::Recursive, window, cx);
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(
            self.state.expansion.expansion.clone(),
        ));
    }

    fn open_in_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let project = self.target.client.project().clone();
        let language = self.target.language.clone();
        let title = self.state.expansion.title.clone();
        let text = self.state.expansion.expansion.clone();
        let workspace = self.workspace.clone();
        let create = project.update(cx, |project, cx| project.create_buffer(language, false, cx));
        cx.emit(DismissEvent);
        window
            .spawn(cx, async move |cx| {
                let buffer = create.await?;
                workspace.update_in(cx, |workspace, window, cx| {
                    buffer.update(cx, |buffer, cx| {
                        buffer.set_text(text, cx);
                        buffer.set_capability(Capability::ReadOnly, cx);
                    });
                    let multi_buffer =
                        cx.new(|cx| MultiBuffer::singleton(buffer, cx).with_title(title));
                    let editor = cx.new(|cx| {
                        let mut editor =
                            Editor::for_multibuffer(multi_buffer, Some(project), window, cx);
                        editor.set_read_only(true);
                        editor
                    });
                    workspace.add_item_to_active_pane(Box::new(editor), None, true, window, cx);
                })?;
                anyhow::Ok(())
            })
            .detach_and_log_err(cx);
    }

    fn cancel(&mut self, _: &menu::Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(DismissEvent);
    }

    fn cancel_editor(
        &mut self,
        _: &editor::actions::Cancel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.emit(DismissEvent);
    }
}

impl EventEmitter<DismissEvent> for MacroExpansionModal {}
impl ModalView for MacroExpansionModal {}

impl Focusable for MacroExpansionModal {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.focus_handle(cx)
    }
}

impl Render for MacroExpansionModal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.pending.is_some();
        let buttons = h_flex()
            .gap_1()
            .when(self.state.can_expand_next_step(), |this| {
                this.child(
                    Button::new("expand-next-step", "Expand Next Step")
                        .disabled(busy)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.expand_next_step(window, cx)),
                        ),
                )
            })
            .when(self.state.can_expand_recursively(), |this| {
                this.child(
                    Button::new("expand-recursively", "Expand Recursively")
                        .disabled(busy)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.expand_recursively(window, cx)),
                        ),
                )
            })
            .child(
                Button::new("open-in-tab", "Open in Tab")
                    .on_click(cx.listener(|this, _, window, cx| this.open_in_tab(window, cx))),
            )
            .child(
                Button::new("copy", "Copy").on_click(cx.listener(|this, _, _, cx| this.copy(cx))),
            )
            .child(
                Button::new("close", "Close")
                    .style(ButtonStyle::Filled)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.cancel(&menu::Cancel, window, cx)),
                    ),
            );

        v_flex()
            .key_context("MacroExpansionModal")
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::cancel_editor))
            .elevation_3(cx)
            .w(rems(48.))
            .child(
                Modal::new("macro-expansion", None)
                    .header(ModalHeader::new().headline(self.state.expansion.title.clone()))
                    .section(
                        Section::new().child(
                            div()
                                .p_2()
                                .rounded_sm()
                                .bg(cx.theme().colors().editor_background)
                                .border_1()
                                .border_color(cx.theme().colors().border_variant)
                                .child(self.editor.clone()),
                        ),
                    )
                    .footer(ModalFooter::new().end_slot(buttons)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::MacroKind;

    fn expansion(title: &str, text: &str, can_expand_further: bool) -> MacroExpansion {
        MacroExpansion {
            title: title.into(),
            macro_name: "foo".into(),
            macro_kind: MacroKind::MacroCall,
            expansion: text.into(),
            can_expand_further,
            error: None,
        }
    }

    #[test]
    fn single_step_expansion_advances_until_fully_expanded() {
        let mut state = ExpansionState {
            mode: ExpansionMode::SingleStep(1),
            expansion: expansion("First level expansion of foo!", "bar!()", true),
        };
        assert!(state.can_expand_next_step());
        assert!(state.can_expand_recursively());
        assert_eq!(state.next_step(), Some(ExpansionMode::SingleStep(2)));

        state
            .apply(
                ExpansionMode::SingleStep(2),
                Some(expansion(
                    "First level expansion of foo!",
                    "fn bar() {}",
                    false,
                )),
            )
            .unwrap();
        assert_eq!(state.mode, ExpansionMode::SingleStep(2));
        assert_eq!(state.expansion.expansion, "fn bar() {}");
        assert!(!state.can_expand_next_step());
        assert_eq!(state.next_step(), None);
        assert!(state.can_expand_recursively());
    }

    #[test]
    fn recursive_expansion_hides_step_buttons() {
        let mut state = ExpansionState {
            mode: ExpansionMode::SingleStep(1),
            expansion: expansion("First level expansion of foo!", "bar!()", true),
        };
        state
            .apply(
                ExpansionMode::Recursive,
                Some(expansion(
                    "Recursive expansion of foo!",
                    "fn bar() {}",
                    true,
                )),
            )
            .unwrap();
        assert_eq!(state.expansion.title, "Recursive expansion of foo!");
        assert!(!state.can_expand_next_step());
        assert!(!state.can_expand_recursively());
        assert_eq!(state.next_step(), None);
    }

    #[test]
    fn errors_keep_the_shown_expansion() {
        let original = expansion("First level expansion of foo!", "bar!()", true);
        let mut state = ExpansionState {
            mode: ExpansionMode::SingleStep(1),
            expansion: original.clone(),
        };
        let failed = MacroExpansion {
            error: Some("macro definition is not found".into()),
            ..expansion("", "", false)
        };
        assert_eq!(
            state.apply(ExpansionMode::SingleStep(2), Some(failed)),
            Err("Failed to expand the macro: macro definition is not found".into())
        );
        assert!(state.apply(ExpansionMode::Recursive, None).is_err());
        assert_eq!(state.mode, ExpansionMode::SingleStep(1));
        assert_eq!(state.expansion, original);
    }

    #[test]
    fn request_params_follow_the_mode() {
        let uri =
            lsp::Uri::from_file_path(if cfg!(windows) { "C:\\a.rs" } else { "/a.rs" }).unwrap();
        let params = |mode| ExpandMacroParams {
            text_document: TextDocumentIdentifier::new(uri.clone()),
            position: Position::new(1, 2),
            recursive: ExpansionMode::is_recursive(mode),
            step: ExpansionMode::step(mode),
        };
        let recursive = serde_json::to_value(params(ExpansionMode::Recursive)).unwrap();
        assert_eq!(recursive["recursive"], true);
        assert!(recursive.get("step").is_none());
        let single = serde_json::to_value(params(ExpansionMode::SingleStep(3))).unwrap();
        assert_eq!(single["recursive"], false);
        assert_eq!(single["step"], 3);
    }
}
