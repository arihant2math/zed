//! Inline Function, Type Alias and Value modal.
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/inlineFunction/RsInlineFunctionDialog.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/inlineTypeAlias/RsInlineTypeAliasDialog.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/inlineValue/RsInlineValueDialog.kt

use gpui::{App, DismissEvent, EventEmitter, FocusHandle, Focusable, Task, Window};
use ui::{Banner, ChoiceCard, Modal, ModalFooter, ModalHeader, Section, Severity, prelude::*};
use workspace::{ModalView, Workspace};

use super::change_signature_modal::ApplyOutcome;
use super::move_items_modal::render_conflict_list;
use crate::{
    RoverClient,
    protocol::{
        self, InlineData, InlineInput, InlineMode, InlineSymbolKind, RefactoringApplyParams,
        RefactoringUserInput,
    },
};

/// The dialog title for inlining a symbol of `kind`.
pub fn title(kind: InlineSymbolKind) -> &'static str {
    match kind {
        InlineSymbolKind::Function => "Inline Function",
        InlineSymbolKind::Method => "Inline Method",
        InlineSymbolKind::TypeAlias => "Inline Type Alias",
        InlineSymbolKind::Variable => "Inline Variable",
        InlineSymbolKind::Constant => "Inline Constant",
    }
}

fn kind_label(kind: InlineSymbolKind) -> &'static str {
    match kind {
        InlineSymbolKind::Function => "Function",
        InlineSymbolKind::Method => "Method",
        InlineSymbolKind::TypeAlias => "Type alias",
        InlineSymbolKind::Variable => "Variable",
        InlineSymbolKind::Constant => "Constant",
    }
}

fn declaration_noun(kind: InlineSymbolKind) -> &'static str {
    match kind {
        InlineSymbolKind::Function => "function",
        InlineSymbolKind::Method => "method",
        InlineSymbolKind::TypeAlias => "type alias",
        InlineSymbolKind::Variable => "variable",
        InlineSymbolKind::Constant => "constant",
    }
}

/// `None` when the number of occurrences is unknown (negative), e.g. because counting took too
/// long.
pub fn occurrences_text(count: i32) -> Option<String> {
    match count {
        count if count < 0 => None,
        1 => Some("1 occurrence".to_string()),
        count => Some(format!("{count} occurrences")),
    }
}

/// The line describing the inlined symbol, e.g. `Function 'foo' (3 occurrences)`.
pub fn header(data: &InlineData) -> String {
    let kind = kind_label(data.symbol_kind);
    match occurrences_text(data.occurrences_count) {
        Some(occurrences) => format!("{kind} '{}' ({occurrences})", data.name),
        None => format!("{kind} '{}'", data.name),
    }
}

fn is_callable(kind: InlineSymbolKind) -> bool {
    matches!(kind, InlineSymbolKind::Function | InlineSymbolKind::Method)
}

/// Whether the usages of the symbol outside of the invocation site may be inlined. Functions can
/// always be inlined everywhere, even when their declaration is read-only.
fn allows_inline_all(data: &InlineData) -> bool {
    is_callable(data.symbol_kind) || data.is_writable
}

fn option_label(data: &InlineData, mode: InlineMode) -> String {
    let kind = data.symbol_kind;
    let noun = declaration_noun(kind);
    match mode {
        InlineMode::InlineAllAndRemove => match kind {
            InlineSymbolKind::TypeAlias => format!("Inline all and remove the {noun}"),
            _ if !data.is_writable => "All invocations in project".to_string(),
            InlineSymbolKind::Function | InlineSymbolKind::Method => {
                format!("Inline all and remove the {noun}")
            }
            InlineSymbolKind::Variable | InlineSymbolKind::Constant => {
                format!("Inline all references and remove the {noun}")
            }
        },
        InlineMode::InlineAllAndKeep => match kind {
            InlineSymbolKind::Variable | InlineSymbolKind::Constant => {
                format!("Inline all references and keep the {noun}")
            }
            _ => format!("Inline all and keep the {noun}"),
        },
        InlineMode::InlineThisOnly => format!("Inline this only and keep the {noun}"),
    }
}

/// A radio option of the modal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineOption {
    pub mode: InlineMode,
    pub label: String,
    pub enabled: bool,
}

/// The applicable inline modes and the one currently chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineChoices {
    options: Vec<InlineOption>,
    selected: InlineMode,
}

impl InlineChoices {
    pub fn new(data: &InlineData) -> Self {
        let option = |mode, enabled| InlineOption {
            mode,
            label: option_label(data, mode),
            enabled,
        };

        if data.allow_inline_this_only {
            return Self {
                options: vec![option(InlineMode::InlineThisOnly, true)],
                selected: InlineMode::InlineThisOnly,
            };
        }

        let inline_all = allows_inline_all(data);
        let mut options = vec![option(InlineMode::InlineAllAndRemove, inline_all)];
        if data.allow_keep_declaration && data.is_writable {
            options.push(option(InlineMode::InlineAllAndKeep, true));
        }
        if data.invoked_on_reference {
            options.push(option(InlineMode::InlineThisOnly, true));
        }
        let selected = if data.invoked_on_reference && !inline_all {
            InlineMode::InlineThisOnly
        } else {
            InlineMode::InlineAllAndRemove
        };
        Self { options, selected }
    }

    pub fn options(&self) -> &[InlineOption] {
        &self.options
    }

    pub fn modes(&self) -> Vec<InlineMode> {
        self.options.iter().map(|option| option.mode).collect()
    }

    pub fn selected(&self) -> InlineMode {
        self.selected
    }

    fn is_enabled(&self, mode: InlineMode) -> bool {
        self.options
            .iter()
            .any(|option| option.mode == mode && option.enabled)
    }

    /// Chooses `mode` if it is offered and enabled, returning whether the choice changed.
    pub fn select(&mut self, mode: InlineMode) -> bool {
        if self.selected == mode || !self.is_enabled(mode) {
            return false;
        }
        self.selected = mode;
        true
    }

    /// Moves the choice to the next (or previous) enabled option, wrapping around.
    pub fn select_adjacent(&mut self, forward: bool) -> bool {
        let enabled: Vec<InlineMode> = self
            .options
            .iter()
            .filter(|option| option.enabled)
            .map(|option| option.mode)
            .collect();
        if enabled.is_empty() {
            return false;
        }
        let next = match enabled.iter().position(|&mode| mode == self.selected) {
            Some(ix) if forward => enabled[(ix + 1) % enabled.len()],
            Some(ix) => enabled[(ix + enabled.len() - 1) % enabled.len()],
            None => enabled[0],
        };
        self.select(next)
    }

    pub fn can_submit(&self) -> bool {
        self.is_enabled(self.selected)
    }

    pub fn apply_params(
        &self,
        session_id: &str,
        force_ignore_conflicts: bool,
    ) -> RefactoringApplyParams {
        RefactoringApplyParams {
            session_id: session_id.to_string(),
            input: RefactoringUserInput::Inline(InlineInput {
                mode: self.selected,
            }),
            force_ignore_conflicts,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    Choosing,
    Conflicts(Vec<String>),
}

/// Asks how a function, method, type alias, variable or constant should be inlined.
pub struct InlineRefactoringModal {
    client: RoverClient,
    session_id: String,
    data: InlineData,
    choices: InlineChoices,
    stage: Stage,
    apply_error: Option<String>,
    focus_handle: FocusHandle,
    apply_task: Option<Task<()>>,
}

impl InlineRefactoringModal {
    pub fn toggle(
        workspace: &mut Workspace,
        client: RoverClient,
        session_id: String,
        data: InlineData,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        workspace.toggle_modal(window, cx, |_, cx| Self::new(client, session_id, data, cx));
    }

    pub fn new(
        client: RoverClient,
        session_id: String,
        data: InlineData,
        cx: &mut Context<Self>,
    ) -> Self {
        let choices = InlineChoices::new(&data);
        Self {
            client,
            session_id,
            data,
            choices,
            stage: Stage::Choosing,
            apply_error: None,
            focus_handle: cx.focus_handle(),
            apply_task: None,
        }
    }

    pub fn choices(&self) -> &InlineChoices {
        &self.choices
    }

    fn select(&mut self, mode: InlineMode, cx: &mut Context<Self>) {
        if self.choices.select(mode) {
            self.apply_error = None;
            cx.notify();
        }
    }

    fn select_next(&mut self, _: &menu::SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        if self.stage == Stage::Choosing && self.choices.select_adjacent(true) {
            cx.notify();
        }
    }

    fn select_previous(
        &mut self,
        _: &menu::SelectPrevious,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.stage == Stage::Choosing && self.choices.select_adjacent(false) {
            cx.notify();
        }
    }

    fn apply(&mut self, force_ignore_conflicts: bool, cx: &mut Context<Self>) {
        if self.apply_task.is_some() {
            return;
        }
        let request = self.client.request::<protocol::RefactoringApply>(
            self.choices
                .apply_params(&self.session_id, force_ignore_conflicts),
            cx,
        );
        self.apply_task = Some(cx.spawn(async move |this, cx| {
            let outcome = ApplyOutcome::new(request.await);
            this.update(cx, |this, cx| {
                this.apply_task = None;
                match outcome {
                    ApplyOutcome::Applied => cx.emit(DismissEvent),
                    ApplyOutcome::Conflicts(conflicts) => this.stage = Stage::Conflicts(conflicts),
                    ApplyOutcome::Failed(error) => {
                        this.stage = Stage::Choosing;
                        this.apply_error = Some(error);
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn confirm(&mut self, _: &menu::Confirm, _: &mut Window, cx: &mut Context<Self>) {
        match self.stage {
            Stage::Choosing => {
                if self.choices.can_submit() {
                    self.apply(false, cx);
                }
            }
            Stage::Conflicts(_) => {
                self.stage = Stage::Choosing;
                self.apply(true, cx);
            }
        }
    }

    fn cancel(&mut self, _: &menu::Cancel, _: &mut Window, cx: &mut Context<Self>) {
        match self.stage {
            Stage::Choosing => cx.emit(DismissEvent),
            Stage::Conflicts(_) => {
                self.stage = Stage::Choosing;
                cx.notify();
            }
        }
    }

    fn render_choosing(&self, cx: &mut Context<Self>) -> Section {
        let options = self.choices.options().iter().map(|option| {
            let mode = option.mode;
            let card = ChoiceCard::radio(
                ("inline-option", mode as usize),
                option.label.clone(),
                mode == self.choices.selected(),
            );
            if option.enabled {
                card.on_click(cx.listener(move |this, _, _, cx| this.select(mode, cx)))
                    .into_any_element()
            } else {
                div().opacity(0.5).child(card).into_any_element()
            }
        });
        Section::new().child(
            v_flex()
                .gap_3()
                .child(Label::new(header(&self.data)))
                .child(v_flex().gap_1().children(options))
                .children(self.apply_error.as_ref().map(|error| {
                    Banner::new()
                        .severity(Severity::Error)
                        .wrap_content(true)
                        .child(Label::new(error.clone()).size(LabelSize::Small))
                })),
        )
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> ModalFooter {
        let (cancel_id, confirm_id, confirm_label, confirm_disabled) = match self.stage {
            Stage::Choosing => (
                "inline-cancel",
                "inline-refactor",
                "Refactor",
                !self.choices.can_submit(),
            ),
            Stage::Conflicts(_) => (
                "inline-conflicts-cancel",
                "inline-conflicts-continue",
                "Continue Anyway",
                false,
            ),
        };
        ModalFooter::new().end_slot(
            h_flex()
                .gap_1()
                .child(Button::new(cancel_id, "Cancel").on_click(
                    cx.listener(|this, _, window, cx| this.cancel(&menu::Cancel, window, cx)),
                ))
                .child(
                    Button::new(confirm_id, confirm_label)
                        .style(ButtonStyle::Filled)
                        .disabled(confirm_disabled || self.apply_task.is_some())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.confirm(&menu::Confirm, window, cx)
                        })),
                ),
        )
    }
}

impl EventEmitter<DismissEvent> for InlineRefactoringModal {}
impl ModalView for InlineRefactoringModal {}

impl Focusable for InlineRefactoringModal {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for InlineRefactoringModal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (headline, section) = match &self.stage {
            Stage::Choosing => (title(self.data.symbol_kind), self.render_choosing(cx)),
            Stage::Conflicts(conflicts) => (
                "Problems Detected",
                Section::new().child(render_conflict_list("inline-conflicts", conflicts)),
            ),
        };
        v_flex()
            .key_context("InlineRefactoringModal")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_previous))
            .elevation_3(cx)
            .w(rems(32.))
            .child(
                Modal::new("inline-refactoring", None)
                    .header(ModalHeader::new().headline(headline))
                    .section(section)
                    .footer(self.render_footer(cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    use InlineMode::*;

    fn data(kind: InlineSymbolKind) -> InlineData {
        InlineData {
            symbol_kind: kind,
            name: "foo".into(),
            occurrences_count: 3,
            is_writable: true,
            invoked_on_reference: false,
            allow_inline_this_only: false,
            allow_keep_declaration: false,
        }
    }

    fn choices(
        kind: InlineSymbolKind,
        is_writable: bool,
        invoked_on_reference: bool,
        allow_inline_this_only: bool,
        allow_keep_declaration: bool,
    ) -> InlineChoices {
        InlineChoices::new(&InlineData {
            is_writable,
            invoked_on_reference,
            allow_inline_this_only,
            allow_keep_declaration,
            ..data(kind)
        })
    }

    fn enabled(choices: &InlineChoices) -> Vec<bool> {
        choices
            .options()
            .iter()
            .map(|option| option.enabled)
            .collect()
    }

    #[test]
    fn inline_modal_titles_and_header() {
        assert_eq!(title(InlineSymbolKind::Function), "Inline Function");
        assert_eq!(title(InlineSymbolKind::Method), "Inline Method");
        assert_eq!(title(InlineSymbolKind::TypeAlias), "Inline Type Alias");
        assert_eq!(title(InlineSymbolKind::Variable), "Inline Variable");
        assert_eq!(title(InlineSymbolKind::Constant), "Inline Constant");

        let mut data = data(InlineSymbolKind::Function);
        assert_eq!(header(&data), "Function 'foo' (3 occurrences)");
        data.occurrences_count = 1;
        assert_eq!(header(&data), "Function 'foo' (1 occurrence)");
        data.occurrences_count = 0;
        assert_eq!(header(&data), "Function 'foo' (0 occurrences)");
        data.occurrences_count = -1;
        assert_eq!(header(&data), "Function 'foo'");
        data.symbol_kind = InlineSymbolKind::TypeAlias;
        assert_eq!(header(&data), "Type alias 'foo'");
    }

    #[test]
    fn inline_modal_option_visibility_matrix() {
        use InlineSymbolKind::*;

        // Invoked on the declaration: only the "inline all" family is applicable.
        let c = choices(Function, true, false, false, true);
        assert_eq!(c.modes(), [InlineAllAndRemove, InlineAllAndKeep]);
        assert_eq!(c.selected(), InlineAllAndRemove);

        let c = choices(Function, true, false, false, false);
        assert_eq!(c.modes(), [InlineAllAndRemove]);

        // Invoked on a reference: "this only" joins the options, "inline all" stays the default.
        let c = choices(Method, true, true, false, true);
        assert_eq!(
            c.modes(),
            [InlineAllAndRemove, InlineAllAndKeep, InlineThisOnly]
        );
        assert_eq!(enabled(&c), [true, true, true]);
        assert_eq!(c.selected(), InlineAllAndRemove);

        // Only this usage can be inlined: it is the single, forced option.
        let c = choices(Function, true, true, true, true);
        assert_eq!(c.modes(), [InlineThisOnly]);
        assert_eq!(c.selected(), InlineThisOnly);
        assert!(c.can_submit());

        // Read-only functions can still be inlined everywhere, but never keep or remove the
        // declaration.
        let c = choices(Function, false, true, false, true);
        assert_eq!(c.modes(), [InlineAllAndRemove, InlineThisOnly]);
        assert_eq!(enabled(&c), [true, true]);
        assert_eq!(c.options()[0].label, "All invocations in project");
        assert_eq!(c.selected(), InlineAllAndRemove);

        // Read-only values can only be inlined at the reference.
        let c = choices(Variable, false, true, false, true);
        assert_eq!(c.modes(), [InlineAllAndRemove, InlineThisOnly]);
        assert_eq!(enabled(&c), [false, true]);
        assert_eq!(c.selected(), InlineThisOnly);
        assert!(c.can_submit());

        let c = choices(Constant, false, false, false, false);
        assert_eq!(c.modes(), [InlineAllAndRemove]);
        assert_eq!(enabled(&c), [false]);
        assert!(!c.can_submit());

        // Type aliases never keep their declaration around after inlining all usages.
        let c = choices(TypeAlias, true, true, false, false);
        assert_eq!(c.modes(), [InlineAllAndRemove, InlineThisOnly]);
        let c = choices(TypeAlias, true, false, false, false);
        assert_eq!(c.modes(), [InlineAllAndRemove]);

        let c = choices(Constant, true, true, false, true);
        assert_eq!(
            c.modes(),
            [InlineAllAndRemove, InlineAllAndKeep, InlineThisOnly]
        );
    }

    #[test]
    fn inline_modal_option_labels() {
        let labels = |c: InlineChoices| -> Vec<String> {
            c.options()
                .iter()
                .map(|option| option.label.clone())
                .collect()
        };
        assert_eq!(
            labels(choices(InlineSymbolKind::Method, true, true, false, true)),
            [
                "Inline all and remove the method",
                "Inline all and keep the method",
                "Inline this only and keep the method",
            ]
        );
        assert_eq!(
            labels(choices(
                InlineSymbolKind::TypeAlias,
                true,
                true,
                false,
                false
            )),
            [
                "Inline all and remove the type alias",
                "Inline this only and keep the type alias",
            ]
        );
        assert_eq!(
            labels(choices(InlineSymbolKind::Variable, true, true, false, true)),
            [
                "Inline all references and remove the variable",
                "Inline all references and keep the variable",
                "Inline this only and keep the variable",
            ]
        );
        assert_eq!(
            labels(choices(
                InlineSymbolKind::Constant,
                false,
                true,
                false,
                false
            )),
            [
                "All invocations in project",
                "Inline this only and keep the constant",
            ]
        );
    }

    #[test]
    fn inline_modal_selection() {
        let mut c = choices(InlineSymbolKind::Function, true, true, false, true);
        assert!(c.select(InlineThisOnly));
        assert!(!c.select(InlineThisOnly));
        assert!(c.select_adjacent(true));
        assert_eq!(c.selected(), InlineAllAndRemove);
        assert!(c.select_adjacent(false));
        assert_eq!(c.selected(), InlineThisOnly);
        assert!(c.select_adjacent(false));
        assert_eq!(c.selected(), InlineAllAndKeep);

        let mut c = choices(InlineSymbolKind::Variable, false, true, false, false);
        assert!(!c.select(InlineAllAndRemove));
        assert!(!c.select_adjacent(true));
        assert_eq!(c.selected(), InlineThisOnly);

        let mut c = choices(InlineSymbolKind::TypeAlias, true, false, false, false);
        assert!(!c.select(InlineThisOnly));
        assert!(!c.select(InlineAllAndKeep));
    }

    #[test]
    fn inline_modal_apply_payload() {
        let mut c = choices(InlineSymbolKind::Constant, true, true, false, true);
        c.select(InlineAllAndKeep);
        assert_eq!(
            serde_json::to_value(c.apply_params("s-1", true)).unwrap(),
            json!({
                "sessionId": "s-1",
                "input": { "kind": "inline", "mode": "inlineAllAndKeep" },
                "forceIgnoreConflicts": true,
            })
        );

        let data: InlineData = serde_json::from_value(json!({
            "symbolKind": "typeAlias",
            "name": "Alias",
            "occurrencesCount": -1,
            "isWritable": true,
            "invokedOnReference": true,
            "allowInlineThisOnly": false,
            "allowKeepDeclaration": false,
        }))
        .unwrap();
        assert_eq!(header(&data), "Type alias 'Alias'");
        assert_eq!(
            InlineChoices::new(&data).modes(),
            [InlineAllAndRemove, InlineThisOnly]
        );
    }
}
