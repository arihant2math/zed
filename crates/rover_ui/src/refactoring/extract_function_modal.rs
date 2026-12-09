//! Extract Function modal.
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractFunction/ui.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractFunction/ExtractFunctionParameterTablePanel.kt

use std::time::Duration;

use anyhow::Result;
use collections::HashMap;
use editor::{Editor, EditorEvent};
use gpui::{
    App, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Subscription, Task, Window,
};
use ui::{
    Checkbox, ContextMenu, DropdownMenu, DropdownStyle, Modal, ModalFooter, ModalHeader, Section,
    ToggleState, prelude::*,
};
use workspace::{ModalView, Workspace};

use super::change_signature_modal::{
    ApplyOutcome, SignaturePreview, VALIDATION_DEBOUNCE, ValidationState, labeled,
    render_conflicts, render_input, render_status_banner, single_line_editor,
};
use crate::{
    RoverClient,
    protocol::{
        self, ExtractFunctionData, ExtractFunctionInput, ExtractFunctionParameter,
        FunctionVisibility, RefactoringApplyParams, RefactoringUserInput,
        RefactoringValidateParams, RefactoringValidateResult,
    },
};

pub const VISIBILITY_OPTIONS: [(FunctionVisibility, &str); 2] = [
    (FunctionVisibility::Private, "Private"),
    (FunctionVisibility::Public, "Public"),
];

pub fn visibility_label(visibility: FunctionVisibility) -> &'static str {
    match visibility {
        FunctionVisibility::Private => "Private",
        FunctionVisibility::Public => "Public",
    }
}

/// The text of the Type column: the parameter type, or `_` when it is unknown.
pub fn parameter_type_label(parameter: &ExtractFunctionParameter) -> &str {
    parameter.ty.as_deref().unwrap_or("_")
}

/// The function being extracted, as edited in the modal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractFunctionForm {
    pub name: String,
    pub visibility: FunctionVisibility,
    pub parameters: Vec<ExtractFunctionParameter>,
}

impl ExtractFunctionForm {
    pub fn new(data: &ExtractFunctionData) -> Self {
        Self {
            name: data.suggested_name.clone(),
            visibility: data.visibility,
            parameters: data.parameters.clone(),
        }
    }

    /// Whether the name is worth sending to the server for validation; an empty name is never
    /// valid.
    pub fn has_name(&self) -> bool {
        !self.name.trim().is_empty()
    }

    fn parameter_mut(&mut self, id: u32) -> Option<&mut ExtractFunctionParameter> {
        self.parameters
            .iter_mut()
            .find(|parameter| parameter.id == id)
    }

    pub fn set_selected(&mut self, id: u32, selected: bool) -> bool {
        self.parameter_mut(id)
            .filter(|parameter| parameter.selected != selected)
            .map(|parameter| parameter.selected = selected)
            .is_some()
    }

    pub fn set_mutable(&mut self, id: u32, is_mutable: bool) -> bool {
        self.parameter_mut(id)
            .filter(|parameter| parameter.is_mutable != is_mutable)
            .map(|parameter| parameter.is_mutable = is_mutable)
            .is_some()
    }

    pub fn set_parameter_name(&mut self, id: u32, name: &str) -> bool {
        self.parameter_mut(id)
            .filter(|parameter| parameter.name != name)
            .map(|parameter| parameter.name = name.to_string())
            .is_some()
    }

    pub fn input(&self) -> ExtractFunctionInput {
        ExtractFunctionInput {
            name: self.name.trim().to_string(),
            visibility: self.visibility,
            parameters: self
                .parameters
                .iter()
                .map(|parameter| ExtractFunctionParameter {
                    name: parameter.name.trim().to_string(),
                    ..parameter.clone()
                })
                .collect(),
        }
    }

    pub fn validate_params(&self, session_id: &str) -> RefactoringValidateParams {
        RefactoringValidateParams {
            session_id: session_id.to_string(),
            input: RefactoringUserInput::ExtractFunction(self.input()),
        }
    }

    pub fn apply_params(
        &self,
        session_id: &str,
        force_ignore_conflicts: bool,
    ) -> RefactoringApplyParams {
        RefactoringApplyParams {
            session_id: session_id.to_string(),
            input: RefactoringUserInput::ExtractFunction(self.input()),
            force_ignore_conflicts,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    Editing,
    Conflicts(Vec<String>),
}

struct ParameterNameEditor {
    editor: Entity<Editor>,
    _subscription: Subscription,
}

/// Asks for the name, visibility and parameters of a function extracted from the selection.
pub struct ExtractFunctionModal {
    client: RoverClient,
    session_id: String,
    form: ExtractFunctionForm,
    name_editor: Entity<Editor>,
    parameter_editors: HashMap<u32, ParameterNameEditor>,
    preview: SignaturePreview,
    validation: ValidationState,
    apply_error: Option<String>,
    stage: Stage,
    submit_after_validation: bool,
    focus_handle: FocusHandle,
    validation_task: Option<Task<()>>,
    apply_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl ExtractFunctionModal {
    pub fn toggle(
        workspace: &mut Workspace,
        client: RoverClient,
        session_id: String,
        data: ExtractFunctionData,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        workspace.toggle_modal(window, cx, |window, cx| {
            Self::new(client, session_id, data, window, cx)
        });
    }

    pub fn new(
        client: RoverClient,
        session_id: String,
        data: ExtractFunctionData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let form = ExtractFunctionForm::new(&data);
        let preview = SignaturePreview::new(&data.signature_preview, client.project(), window, cx);
        let name_editor = single_line_editor(&form.name, window, cx);
        name_editor.update(cx, |editor, cx| {
            editor.select_all(&Default::default(), window, cx)
        });
        let subscriptions = vec![cx.subscribe(&name_editor, |this, editor, event, cx| {
            if matches!(event, EditorEvent::BufferEdited) {
                this.form.name = editor.read(cx).text(cx);
                this.input_changed(VALIDATION_DEBOUNCE, cx);
            }
        })];

        let parameter_editors = form
            .parameters
            .iter()
            .map(|parameter| {
                let id = parameter.id;
                let editor = single_line_editor(&parameter.name, window, cx);
                let subscription = cx.subscribe(&editor, move |this, editor, event, cx| {
                    if matches!(event, EditorEvent::BufferEdited) {
                        let name = editor.read(cx).text(cx);
                        if this.form.set_parameter_name(id, &name) {
                            this.input_changed(VALIDATION_DEBOUNCE, cx);
                        }
                    }
                });
                (
                    id,
                    ParameterNameEditor {
                        editor,
                        _subscription: subscription,
                    },
                )
            })
            .collect();

        let mut this = Self {
            client,
            session_id,
            form,
            name_editor,
            parameter_editors,
            preview,
            validation: ValidationState::default(),
            apply_error: None,
            stage: Stage::Editing,
            submit_after_validation: false,
            focus_handle: cx.focus_handle(),
            validation_task: None,
            apply_task: None,
            _subscriptions: subscriptions,
        };
        this.input_changed(Duration::ZERO, cx);
        this
    }

    pub fn form(&self) -> &ExtractFunctionForm {
        &self.form
    }

    pub fn validation(&self) -> &ValidationState {
        &self.validation
    }

    fn input_changed(&mut self, delay: Duration, cx: &mut Context<Self>) {
        self.apply_error = None;
        if self.form.has_name() {
            self.schedule_validation(delay, cx);
        } else {
            self.validation_task = None;
            self.validation = ValidationState::default();
            cx.notify();
        }
    }

    fn schedule_validation(&mut self, delay: Duration, cx: &mut Context<Self>) {
        self.validation.invalidate();
        self.validation_task = Some(cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let Ok(request) = this.update(cx, |this, cx| {
                this.client.request::<protocol::RefactoringValidate>(
                    this.form.validate_params(&this.session_id),
                    cx,
                )
            }) else {
                return;
            };
            let result = request.await;
            this.update(cx, |this, cx| this.finish_validation(result, cx))
                .ok();
        }));
        cx.notify();
    }

    fn finish_validation(
        &mut self,
        result: Result<RefactoringValidateResult>,
        cx: &mut Context<Self>,
    ) {
        self.validation_task = None;
        if let Some(preview) = self.validation.update(result) {
            self.preview.set_text(preview, cx);
        }
        if std::mem::take(&mut self.submit_after_validation) && self.validation.can_submit() {
            self.apply(false, cx);
        }
        cx.notify();
    }

    fn set_visibility(&mut self, visibility: FunctionVisibility, cx: &mut Context<Self>) {
        if self.form.visibility != visibility {
            self.form.visibility = visibility;
            self.input_changed(Duration::ZERO, cx);
        }
    }

    fn set_selected(&mut self, id: u32, selected: bool, cx: &mut Context<Self>) {
        if self.form.set_selected(id, selected) {
            self.input_changed(Duration::ZERO, cx);
        }
    }

    fn set_mutable(&mut self, id: u32, is_mutable: bool, cx: &mut Context<Self>) {
        if self.form.set_mutable(id, is_mutable) {
            self.input_changed(Duration::ZERO, cx);
        }
    }

    fn apply(&mut self, force_ignore_conflicts: bool, cx: &mut Context<Self>) {
        if self.apply_task.is_some() {
            return;
        }
        let request = self.client.request::<protocol::RefactoringApply>(
            self.form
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
                        this.stage = Stage::Editing;
                        this.apply_error = Some(error);
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn confirm(&mut self, _: &menu::Confirm, window: &mut Window, cx: &mut Context<Self>) {
        match self.stage {
            Stage::Editing => {
                if self.validation.pending {
                    self.submit_after_validation = true;
                    self.schedule_validation(Duration::ZERO, cx);
                } else if self.validation.can_submit() {
                    self.apply(false, cx);
                }
            }
            Stage::Conflicts(_) => self.continue_despite_conflicts(window, cx),
        }
    }

    fn continue_despite_conflicts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stage = Stage::Editing;
        window.focus(&self.name_editor.focus_handle(cx), cx);
        self.apply(true, cx);
    }

    fn cancel(&mut self, _: &menu::Cancel, window: &mut Window, cx: &mut Context<Self>) {
        match self.stage {
            Stage::Editing => cx.emit(DismissEvent),
            Stage::Conflicts(_) => {
                self.stage = Stage::Editing;
                window.focus(&self.name_editor.focus_handle(cx), cx);
                cx.notify();
            }
        }
    }

    fn cancel_editor(
        &mut self,
        _: &editor::actions::Cancel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel(&menu::Cancel, window, cx);
    }

    fn render_visibility(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let current = self.form.visibility;
        let menu = ContextMenu::build(window, cx, move |mut menu, _, _| {
            for (visibility, label) in VISIBILITY_OPTIONS {
                let this = this.clone();
                menu = menu.toggleable_entry(
                    label,
                    visibility == current,
                    IconPosition::Start,
                    None,
                    move |_, cx| {
                        this.update(cx, |this, cx| this.set_visibility(visibility, cx))
                            .ok();
                    },
                );
            }
            menu
        });
        DropdownMenu::new(
            "extract-function-visibility",
            visibility_label(current),
            menu,
        )
        .style(DropdownStyle::Outlined)
    }

    fn render_parameters(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let header = h_flex()
            .gap_2()
            .px_1()
            .child(div().w(rems(1.5)))
            .child(
                div().flex_1().child(
                    Label::new("Name")
                        .size(LabelSize::XSmall)
                        .color(Color::Muted),
                ),
            )
            .child(
                div().flex_1().child(
                    Label::new("Type")
                        .size(LabelSize::XSmall)
                        .color(Color::Muted),
                ),
            )
            .child(
                div().w(rems(4.)).child(
                    Label::new("Mutable")
                        .size(LabelSize::XSmall)
                        .color(Color::Muted),
                ),
            );

        let rows = self.form.parameters.iter().filter_map(|parameter| {
            let editor = &self.parameter_editors.get(&parameter.id)?.editor;
            let id = parameter.id;
            Some(
                h_flex()
                    .gap_2()
                    .p_1()
                    .child(
                        div().w(rems(1.5)).child(
                            Checkbox::new(
                                ("extract-function-parameter-selected", id as usize),
                                ToggleState::from(parameter.selected),
                            )
                            .on_click(cx.listener(
                                move |this, state: &ToggleState, _, cx| {
                                    this.set_selected(id, state.selected(), cx)
                                },
                            )),
                        ),
                    )
                    .child(div().flex_1().child(render_input(editor, true, cx)))
                    .child(
                        div().flex_1().child(
                            Label::new(parameter_type_label(parameter).to_string())
                                .buffer_font(cx)
                                .size(LabelSize::Small),
                        ),
                    )
                    .child(
                        div().w(rems(4.)).child(
                            Checkbox::new(
                                ("extract-function-parameter-mutable", id as usize),
                                ToggleState::from(parameter.is_mutable),
                            )
                            .on_click(cx.listener(
                                move |this, state: &ToggleState, _, cx| {
                                    this.set_mutable(id, state.selected(), cx)
                                },
                            )),
                        ),
                    ),
            )
        });

        v_flex().gap_1().child(header).child(
            v_flex()
                .id("extract-function-parameters")
                .max_h(rems(16.))
                .overflow_y_scroll()
                .children(rows)
                .when(self.form.parameters.is_empty(), |this| {
                    this.child(
                        div().p_2().child(
                            Label::new("No parameters")
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                        ),
                    )
                }),
        )
    }

    fn render_editing(&self, window: &mut Window, cx: &mut Context<Self>) -> Section {
        Section::new().child(
            v_flex()
                .gap_3()
                .child(labeled("Name", render_input(&self.name_editor, true, cx)))
                .child(labeled("Visibility", self.render_visibility(window, cx)))
                .child(labeled("Parameters", self.render_parameters(cx)))
                .child(labeled("Signature", self.preview.render(cx)))
                .children(render_status_banner(
                    &self.validation,
                    self.apply_error.as_deref(),
                )),
        )
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> ModalFooter {
        let (cancel_id, confirm_id, confirm_label, confirm_disabled) = match self.stage {
            Stage::Editing => (
                "extract-function-cancel",
                "extract-function-extract",
                "Extract",
                !self.validation.can_submit(),
            ),
            Stage::Conflicts(_) => (
                "extract-function-conflicts-cancel",
                "extract-function-conflicts-continue",
                "Continue",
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

impl EventEmitter<DismissEvent> for ExtractFunctionModal {}
impl ModalView for ExtractFunctionModal {}

impl Focusable for ExtractFunctionModal {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.stage {
            Stage::Editing => self.name_editor.focus_handle(cx),
            Stage::Conflicts(_) => self.focus_handle.clone(),
        }
    }
}

impl Render for ExtractFunctionModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (headline, section) = match &self.stage {
            Stage::Editing => ("Extract Function", self.render_editing(window, cx)),
            Stage::Conflicts(conflicts) => {
                if !self.focus_handle.contains_focused(window, cx) {
                    window.focus(&self.focus_handle, cx);
                }
                (
                    "Problems Detected",
                    Section::new().child(render_conflicts(conflicts)),
                )
            }
        };
        v_flex()
            .key_context("ExtractFunctionModal")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::cancel_editor))
            .elevation_3(cx)
            .w(rems(40.))
            .child(
                Modal::new("extract-function", None)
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

    fn parameter(
        id: u32,
        name: &str,
        ty: Option<&str>,
        selected: bool,
    ) -> ExtractFunctionParameter {
        ExtractFunctionParameter {
            id,
            name: name.into(),
            ty: ty.map(Into::into),
            selected,
            is_mutable: false,
        }
    }

    fn data() -> ExtractFunctionData {
        ExtractFunctionData {
            suggested_name: String::new(),
            visibility: FunctionVisibility::Private,
            parameters: vec![
                parameter(0, "a", Some("i32"), true),
                parameter(1, "v", Some("Vec<String>"), true),
                parameter(2, "x", None, false),
            ],
            signature_preview: "fn (a: i32, v: Vec<String>)".into(),
        }
    }

    #[test]
    fn extract_function_starts_without_name() {
        let form = ExtractFunctionForm::new(&data());
        assert!(!form.has_name());
        assert!(!ValidationState::default().can_submit());

        let mut data = data();
        data.suggested_name = "compute".into();
        let form = ExtractFunctionForm::new(&data);
        assert!(form.has_name());
        assert_eq!(form.name, "compute");
    }

    #[test]
    fn extract_function_type_column() {
        let data = data();
        let labels: Vec<_> = data.parameters.iter().map(parameter_type_label).collect();
        assert_eq!(labels, ["i32", "Vec<String>", "_"]);
    }

    #[test]
    fn extract_function_visibility_labels() {
        assert_eq!(visibility_label(FunctionVisibility::Private), "Private");
        assert_eq!(visibility_label(FunctionVisibility::Public), "Public");
        assert_eq!(VISIBILITY_OPTIONS[0].0, FunctionVisibility::Private);
    }

    #[test]
    fn extract_function_parameter_edits() {
        let mut form = ExtractFunctionForm::new(&data());
        assert!(form.set_selected(2, true));
        assert!(!form.set_selected(2, true));
        assert!(form.set_selected(0, false));
        assert!(form.set_mutable(1, true));
        assert!(!form.set_mutable(1, true));
        assert!(form.set_parameter_name(1, "values"));
        assert!(!form.set_parameter_name(1, "values"));
        assert!(!form.set_selected(7, true));
        assert!(!form.set_parameter_name(7, "y"));

        let input = form.input();
        assert_eq!(
            input.parameters,
            [
                parameter(0, "a", Some("i32"), false),
                ExtractFunctionParameter {
                    is_mutable: true,
                    ..parameter(1, "values", Some("Vec<String>"), true)
                },
                parameter(2, "x", None, true),
            ]
        );
    }

    #[test]
    fn extract_function_validation_error_display() {
        let mut validation = ValidationState::pending();
        assert!(!validation.can_submit());
        let preview = validation.update(Ok(RefactoringValidateResult {
            valid: false,
            error: Some("Invalid parameter name `1a`".into()),
            signature_preview: Some("fn foo(1a: i32)".into()),
            warning: None,
        }));
        assert_eq!(preview.as_deref(), Some("fn foo(1a: i32)"));
        assert!(!validation.can_submit());
        assert_eq!(
            super::super::change_signature_modal::status_message(&validation, None),
            Some((ui::Severity::Error, "Invalid parameter name `1a`"))
        );

        validation.invalidate();
        validation.update(Ok(RefactoringValidateResult {
            valid: true,
            error: None,
            signature_preview: Some("fn foo(a: i32)".into()),
            warning: None,
        }));
        assert!(validation.can_submit());
        assert_eq!(validation.error, None);
    }

    #[test]
    fn extract_function_serialized_payloads() {
        let mut form = ExtractFunctionForm::new(&data());
        form.name = " compute ".into();
        form.visibility = FunctionVisibility::Public;
        form.set_mutable(0, true);
        form.set_selected(1, false);
        form.set_parameter_name(2, " y ");

        let apply = serde_json::to_value(form.apply_params("s-7", false)).unwrap();
        assert_eq!(
            apply,
            json!({
                "sessionId": "s-7",
                "input": {
                    "kind": "extractFunction",
                    "name": "compute",
                    "visibility": "public",
                    "parameters": [
                        { "id": 0, "name": "a", "ty": "i32", "selected": true, "isMutable": true },
                        { "id": 1, "name": "v", "ty": "Vec<String>", "selected": false, "isMutable": false },
                        { "id": 2, "name": "y", "ty": null, "selected": false, "isMutable": false },
                    ],
                },
                "forceIgnoreConflicts": false,
            })
        );

        let validate = serde_json::to_value(form.validate_params("s-7")).unwrap();
        assert_eq!(
            validate,
            json!({ "sessionId": "s-7", "input": apply["input"] })
        );
    }

    #[test]
    fn extract_function_parses_prepared_data() {
        let data: ExtractFunctionData = serde_json::from_value(json!({
            "suggestedName": "",
            "visibility": "private",
            "parameters": [
                { "id": 3, "name": "it", "ty": "&mut Foo", "selected": true, "isMutable": false },
            ],
            "signaturePreview": "fn (it: &mut Foo)",
        }))
        .unwrap();
        let form = ExtractFunctionForm::new(&data);
        assert_eq!(form.visibility, FunctionVisibility::Private);
        assert_eq!(
            form.parameters,
            [parameter(3, "it", Some("&mut Foo"), true)]
        );
    }
}
