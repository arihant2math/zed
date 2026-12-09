//! Change Signature modal.
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/changeSignature/RsChangeSignatureDialog.kt

use std::time::Duration;

use anyhow::Result;
use collections::HashMap;
use editor::{Editor, EditorEvent, EditorMode};
use gpui::{
    App, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Subscription, Task, Window,
};
use language::{Buffer, Capability};
use multi_buffer::MultiBuffer;
use project::Project;
use ui::{
    Banner, Checkbox, ContextMenu, IconButtonShape, Modal, ModalFooter, ModalHeader, PopoverMenu,
    Section, Severity, ToggleState, Tooltip, prelude::*,
};
use util::ResultExt as _;
use workspace::{ModalView, Workspace};

use crate::{
    RoverClient,
    protocol::{
        self, ChangeSignatureData, ChangeSignatureInput, ChangeSignatureParameter,
        RefactoringApplyParams, RefactoringApplyResult, RefactoringApplyStatus,
        RefactoringUserInput, RefactoringValidateParams, RefactoringValidateResult,
    },
};

/// How long the modal waits after the last edit before asking the server to validate the input.
pub(crate) const VALIDATION_DEBOUNCE: Duration = Duration::from_millis(250);

const DEFAULT_VISIBILITY_HINTS: [&str; 4] = ["", "pub", "pub(crate)", "pub(super)"];

/// The visibilities offered by the visibility dropdown: the current one first, then the presets,
/// without duplicates.
pub fn visibility_hints(current: &str, hints: &[String]) -> Vec<String> {
    let presets: Vec<&str> = if hints.is_empty() {
        DEFAULT_VISIBILITY_HINTS.to_vec()
    } else {
        hints.iter().map(String::as_str).collect()
    };
    let mut result: Vec<String> = Vec::with_capacity(presets.len() + 1);
    for hint in std::iter::once(current).chain(presets) {
        if !result.iter().any(|existing| existing == hint) {
            result.push(hint.to_string());
        }
    }
    result
}

/// The pattern of a parameter added to a signature that currently has `count` parameters.
pub fn new_parameter_pattern(count: usize) -> String {
    format!("p{count}")
}

/// The rows of an editable table together with the selected row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowTable<R> {
    rows: Vec<R>,
    selected: Option<usize>,
}

impl<R> RowTable<R> {
    pub fn new(rows: Vec<R>) -> Self {
        let selected = (!rows.is_empty()).then_some(0);
        Self { rows, selected }
    }

    pub fn rows(&self) -> &[R] {
        &self.rows
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn select(&mut self, ix: usize) {
        if ix < self.rows.len() {
            self.selected = Some(ix);
        }
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut R> {
        self.rows.iter_mut()
    }

    /// Appends `row` and selects it.
    pub fn push(&mut self, row: R) {
        self.rows.push(row);
        self.selected = Some(self.rows.len() - 1);
    }

    /// Removes the selected row and selects the row that took its place, or the new last row.
    pub fn remove_selected(&mut self) -> Option<R> {
        let ix = self.selected?;
        let row = self.rows.remove(ix);
        self.selected = if self.rows.is_empty() {
            None
        } else {
            Some(ix.min(self.rows.len() - 1))
        };
        Some(row)
    }

    pub fn can_move_up(&self) -> bool {
        self.selected.is_some_and(|ix| ix > 0)
    }

    pub fn can_move_down(&self) -> bool {
        self.selected.is_some_and(|ix| ix + 1 < self.rows.len())
    }

    /// Swaps the selected row with the one above it; the selection follows the row.
    pub fn move_selected_up(&mut self) -> bool {
        match self.selected {
            Some(ix) if ix > 0 => {
                self.rows.swap(ix - 1, ix);
                self.selected = Some(ix - 1);
                true
            }
            _ => false,
        }
    }

    /// Swaps the selected row with the one below it; the selection follows the row.
    pub fn move_selected_down(&mut self) -> bool {
        match self.selected {
            Some(ix) if ix + 1 < self.rows.len() => {
                self.rows.swap(ix, ix + 1);
                self.selected = Some(ix + 1);
                true
            }
            _ => false,
        }
    }
}

/// A row of the parameters table. `id` identifies the row across reorders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParameterRow {
    pub id: usize,
    pub parameter: ChangeSignatureParameter,
}

impl ParameterRow {
    /// The default value can only be given to parameters that callers do not pass yet.
    pub fn is_new(&self) -> bool {
        self.parameter.old_index.is_none()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ParameterField {
    Pattern,
    Type,
    DefaultValue,
}

/// The signature edited in the modal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeSignatureForm {
    pub name: String,
    pub visibility: String,
    pub allows_visibility_change: bool,
    pub return_type: String,
    pub is_async: bool,
    pub is_unsafe: bool,
    pub parameters: RowTable<ParameterRow>,
    original_visibility: String,
    next_row_id: usize,
}

impl ChangeSignatureForm {
    pub fn new(data: &ChangeSignatureData) -> Self {
        let rows: Vec<_> = data
            .parameters
            .iter()
            .cloned()
            .enumerate()
            .map(|(id, parameter)| ParameterRow { id, parameter })
            .collect();
        Self {
            name: data.name.clone(),
            visibility: data.visibility.clone(),
            allows_visibility_change: data.allows_visibility_change,
            return_type: data.return_type.clone(),
            is_async: data.is_async,
            is_unsafe: data.is_unsafe,
            next_row_id: rows.len(),
            parameters: RowTable::new(rows),
            original_visibility: data.visibility.clone(),
        }
    }

    /// Appends a new parameter `p<N>` without a type and selects it. Returns the id of its row.
    pub fn add_parameter(&mut self) -> usize {
        let id = self.next_row_id;
        self.next_row_id += 1;
        self.parameters.push(ParameterRow {
            id,
            parameter: ChangeSignatureParameter {
                old_index: None,
                pattern: new_parameter_pattern(self.parameters.len()),
                ty: String::new(),
                default_value: String::new(),
            },
        });
        id
    }

    pub fn row(&self, id: usize) -> Option<&ParameterRow> {
        self.parameters.rows().iter().find(|row| row.id == id)
    }

    pub fn select_row(&mut self, id: usize) {
        if let Some(ix) = self.parameters.rows().iter().position(|row| row.id == id) {
            self.parameters.select(ix);
        }
    }

    /// Updates a field of the parameter in row `id`, returning whether anything changed.
    pub fn set_parameter_field(&mut self, id: usize, field: ParameterField, text: &str) -> bool {
        let Some(row) = self.parameters.iter_mut().find(|row| row.id == id) else {
            return false;
        };
        if field == ParameterField::DefaultValue && !row.is_new() {
            return false;
        }
        let value = match field {
            ParameterField::Pattern => &mut row.parameter.pattern,
            ParameterField::Type => &mut row.parameter.ty,
            ParameterField::DefaultValue => &mut row.parameter.default_value,
        };
        if value == text {
            return false;
        }
        *value = text.to_string();
        true
    }

    pub fn input(&self) -> ChangeSignatureInput {
        let visibility = if self.allows_visibility_change {
            self.visibility.trim()
        } else {
            &self.original_visibility
        };
        let return_type = self.return_type.trim();
        ChangeSignatureInput {
            name: self.name.trim().to_string(),
            visibility: visibility.to_string(),
            return_type: return_type.to_string(),
            is_async: self.is_async,
            is_unsafe: self.is_unsafe,
            parameters: self
                .parameters
                .rows()
                .iter()
                .map(|row| row.parameter.clone())
                .collect(),
        }
    }

    pub fn validate_params(&self, session_id: &str) -> RefactoringValidateParams {
        RefactoringValidateParams {
            session_id: session_id.to_string(),
            input: RefactoringUserInput::ChangeSignature(self.input()),
        }
    }

    pub fn apply_params(
        &self,
        session_id: &str,
        force_ignore_conflicts: bool,
    ) -> RefactoringApplyParams {
        RefactoringApplyParams {
            session_id: session_id.to_string(),
            input: RefactoringUserInput::ChangeSignature(self.input()),
            force_ignore_conflicts,
        }
    }
}

/// The outcome of the latest `rover/refactoring/validate` round trip.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ValidationState {
    /// The input changed since the last result arrived.
    pub pending: bool,
    pub valid: bool,
    pub error: Option<String>,
    pub warning: Option<String>,
}

impl ValidationState {
    pub fn valid() -> Self {
        Self {
            valid: true,
            ..Self::default()
        }
    }

    pub fn pending() -> Self {
        Self {
            pending: true,
            ..Self::default()
        }
    }

    pub fn invalidate(&mut self) {
        self.pending = true;
    }

    /// Records a validation result, returning the new signature preview, if any.
    pub fn update(&mut self, result: Result<RefactoringValidateResult>) -> Option<String> {
        self.pending = false;
        match result {
            Ok(result) => {
                self.valid = result.valid;
                self.error = if result.valid {
                    None
                } else {
                    Some(result.error.unwrap_or_else(|| "Invalid input".to_string()))
                };
                self.warning = result.warning;
                result.signature_preview
            }
            Err(error) => {
                self.valid = false;
                self.error = Some(format!("Validation failed: {error:#}"));
                self.warning = None;
                None
            }
        }
    }

    pub fn can_submit(&self) -> bool {
        !self.pending && self.valid
    }
}

/// What the modal does after a `rover/refactoring/apply` request finishes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApplyOutcome {
    Applied,
    Conflicts(Vec<String>),
    Failed(String),
}

impl ApplyOutcome {
    pub fn new(result: Result<RefactoringApplyResult>) -> Self {
        let result = match result {
            Ok(result) => result,
            Err(error) => return Self::Failed(format!("Refactoring failed: {error:#}")),
        };
        match result.status {
            RefactoringApplyStatus::Applied => Self::Applied,
            RefactoringApplyStatus::Conflicts => Self::Conflicts(result.conflicts),
            RefactoringApplyStatus::Error => Self::Failed(
                result
                    .error
                    .unwrap_or_else(|| "Refactoring failed".to_string()),
            ),
            RefactoringApplyStatus::NeedsStep => {
                Self::Failed("The refactoring requested an unexpected additional step".to_string())
            }
        }
    }
}

/// A read-only, Rust-highlighted editor showing a signature.
pub(crate) struct SignaturePreview {
    buffer: Entity<Buffer>,
    editor: Entity<Editor>,
}

impl SignaturePreview {
    pub(crate) fn new<V: 'static>(
        text: &str,
        project: &Entity<Project>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let languages = project.read(cx).languages().clone();
        let buffer = cx.new(|cx| {
            let mut buffer = Buffer::local(text, cx);
            buffer.set_language_registry(languages.clone());
            buffer.set_capability(Capability::ReadOnly, cx);
            buffer
        });
        let load_rust = languages.language_for_name("Rust");
        let language_buffer = buffer.clone();
        cx.spawn(async move |_, cx| {
            if let Some(language) = load_rust.await.log_err() {
                language_buffer.update(cx, |buffer, cx| buffer.set_language(Some(language), cx));
            }
        })
        .detach();
        let multi_buffer = cx.new(|cx| MultiBuffer::singleton(buffer.clone(), cx));
        let editor = cx.new(|cx| {
            let mut editor = Editor::new(
                EditorMode::AutoHeight {
                    min_lines: 1,
                    max_lines: Some(12),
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
        Self { buffer, editor }
    }

    pub(crate) fn set_text(&self, text: String, cx: &mut App) {
        self.buffer.update(cx, |buffer, cx| {
            if buffer.text() != text {
                buffer.set_text(text, cx);
            }
        });
    }

    pub(crate) fn render(&self, cx: &App) -> impl IntoElement {
        div()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().colors().border_variant)
            .bg(cx.theme().colors().editor_background)
            .child(self.editor.clone())
    }
}

pub(crate) fn single_line_editor(text: &str, window: &mut Window, cx: &mut App) -> Entity<Editor> {
    cx.new(|cx| {
        let mut editor = Editor::single_line(window, cx);
        editor.set_text(text, window, cx);
        editor
    })
}

pub(crate) fn render_input(editor: &Entity<Editor>, enabled: bool, cx: &App) -> Div {
    div()
        .w_full()
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(cx.theme().colors().border_variant)
        .bg(cx.theme().colors().editor_background)
        .when(!enabled, |this| this.opacity(0.5))
        .child(editor.clone())
}

pub(crate) fn labeled(label: &'static str, field: impl IntoElement) -> Div {
    v_flex()
        .gap_1()
        .child(Label::new(label).size(LabelSize::Small).color(Color::Muted))
        .child(field)
}

/// The message shown under the form: an apply or validation error, or else a validation warning.
pub fn status_message<'a>(
    validation: &'a ValidationState,
    apply_error: Option<&'a str>,
) -> Option<(Severity, &'a str)> {
    if let Some(error) = apply_error.or(validation.error.as_deref()) {
        Some((Severity::Error, error))
    } else {
        Some((Severity::Warning, validation.warning.as_deref()?))
    }
}

pub(crate) fn render_status_banner(
    validation: &ValidationState,
    apply_error: Option<&str>,
) -> Option<impl IntoElement> {
    let (severity, message) = status_message(validation, apply_error)?;
    Some(
        Banner::new()
            .severity(severity)
            .wrap_content(true)
            .child(Label::new(message.to_string()).size(LabelSize::Small)),
    )
}

pub(crate) fn render_conflicts(conflicts: &[String]) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(Label::new("The following problems were found:"))
        .children(conflicts.iter().map(|conflict| {
            h_flex()
                .gap_1()
                .child(
                    Icon::new(IconName::Warning)
                        .size(IconSize::Small)
                        .color(Color::Warning),
                )
                .child(Label::new(conflict.clone()).size(LabelSize::Small))
        }))
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    Editing,
    Conflicts(Vec<String>),
}

struct ParameterEditors {
    pattern: Entity<Editor>,
    ty: Entity<Editor>,
    default_value: Entity<Editor>,
    _subscriptions: Vec<Subscription>,
}

/// Edits the name, visibility, return type, modifiers and parameters of a function.
pub struct ChangeSignatureModal {
    client: RoverClient,
    session_id: String,
    form: ChangeSignatureForm,
    visibility_hints: Vec<String>,
    name_editor: Entity<Editor>,
    visibility_editor: Option<Entity<Editor>>,
    return_type_editor: Entity<Editor>,
    parameter_editors: HashMap<usize, ParameterEditors>,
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

impl ChangeSignatureModal {
    pub fn toggle(
        workspace: &mut Workspace,
        client: RoverClient,
        session_id: String,
        data: ChangeSignatureData,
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
        data: ChangeSignatureData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let form = ChangeSignatureForm::new(&data);
        let preview = SignaturePreview::new(&data.signature_preview, client.project(), window, cx);

        let name_editor = single_line_editor(&form.name, window, cx);
        let return_type_editor = single_line_editor(&form.return_type, window, cx);
        return_type_editor.update(cx, |editor, cx| {
            editor.set_placeholder_text("()", window, cx)
        });
        let visibility_editor = form
            .allows_visibility_change
            .then(|| single_line_editor(&form.visibility, window, cx));

        let mut subscriptions = vec![
            cx.subscribe(&name_editor, |this, editor, event, cx| {
                if matches!(event, EditorEvent::BufferEdited) {
                    this.form.name = editor.read(cx).text(cx);
                    this.input_changed(cx);
                }
            }),
            cx.subscribe(&return_type_editor, |this, editor, event, cx| {
                if matches!(event, EditorEvent::BufferEdited) {
                    this.form.return_type = editor.read(cx).text(cx);
                    this.input_changed(cx);
                }
            }),
        ];
        if let Some(visibility_editor) = &visibility_editor {
            subscriptions.push(cx.subscribe(visibility_editor, |this, editor, event, cx| {
                if matches!(event, EditorEvent::BufferEdited) {
                    this.form.visibility = editor.read(cx).text(cx);
                    this.input_changed(cx);
                }
            }));
        }

        let mut this = Self {
            client,
            session_id,
            visibility_hints: visibility_hints(&data.visibility, &data.visibility_hints),
            name_editor,
            visibility_editor,
            return_type_editor,
            parameter_editors: HashMap::default(),
            preview,
            validation: ValidationState::valid(),
            apply_error: None,
            stage: Stage::Editing,
            submit_after_validation: false,
            focus_handle: cx.focus_handle(),
            validation_task: None,
            apply_task: None,
            _subscriptions: subscriptions,
            form,
        };
        let rows: Vec<_> = this.form.parameters.rows().to_vec();
        for row in &rows {
            this.create_parameter_editors(row, window, cx);
        }
        this
    }

    pub fn form(&self) -> &ChangeSignatureForm {
        &self.form
    }

    pub fn validation(&self) -> &ValidationState {
        &self.validation
    }

    fn create_parameter_editors(
        &mut self,
        row: &ParameterRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Editor> {
        let id = row.id;
        let pattern = single_line_editor(&row.parameter.pattern, window, cx);
        let ty = single_line_editor(&row.parameter.ty, window, cx);
        let default_value = single_line_editor(&row.parameter.default_value, window, cx);
        if !row.is_new() {
            default_value.update(cx, |editor, _| editor.set_read_only(true));
        }
        let subscriptions = [
            (pattern.clone(), ParameterField::Pattern),
            (ty.clone(), ParameterField::Type),
            (default_value.clone(), ParameterField::DefaultValue),
        ]
        .into_iter()
        .map(|(editor, field)| {
            cx.subscribe(
                &editor,
                move |this, editor, event: &EditorEvent, cx| match event {
                    EditorEvent::BufferEdited => {
                        let text = editor.read(cx).text(cx);
                        if this.form.set_parameter_field(id, field, &text) {
                            this.input_changed(cx);
                        }
                    }
                    EditorEvent::Focused => {
                        this.form.select_row(id);
                        cx.notify();
                    }
                    _ => {}
                },
            )
        })
        .collect();
        self.parameter_editors.insert(
            id,
            ParameterEditors {
                pattern: pattern.clone(),
                ty,
                default_value,
                _subscriptions: subscriptions,
            },
        );
        pattern
    }

    fn input_changed(&mut self, cx: &mut Context<Self>) {
        self.apply_error = None;
        self.schedule_validation(VALIDATION_DEBOUNCE, cx);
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

    fn add_parameter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.form.add_parameter();
        if let Some(row) = self.form.row(id).cloned() {
            let pattern = self.create_parameter_editors(&row, window, cx);
            window.focus(&pattern.focus_handle(cx), cx);
        }
        self.input_changed(cx);
    }

    fn remove_parameter(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.form.parameters.remove_selected() {
            self.parameter_editors.remove(&row.id);
            self.input_changed(cx);
        }
    }

    fn move_parameter_up(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.form.parameters.move_selected_up() {
            self.input_changed(cx);
        }
    }

    fn move_parameter_down(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.form.parameters.move_selected_down() {
            self.input_changed(cx);
        }
    }

    fn set_async(&mut self, is_async: bool, cx: &mut Context<Self>) {
        self.form.is_async = is_async;
        self.input_changed(cx);
    }

    fn set_unsafe(&mut self, is_unsafe: bool, cx: &mut Context<Self>) {
        self.form.is_unsafe = is_unsafe;
        self.input_changed(cx);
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

    fn render_visibility(
        &self,
        editor: &Entity<Editor>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let hints = self.visibility_hints.clone();
        let editor_for_menu = editor.clone();
        h_flex()
            .gap_1()
            .child(render_input(editor, true, cx))
            .child(
                PopoverMenu::new("change-signature-visibility-presets")
                    .trigger(
                        IconButton::new(
                            "change-signature-visibility-trigger",
                            IconName::ChevronDown,
                        )
                        .icon_size(IconSize::Small),
                    )
                    .menu(move |window, cx| {
                        let hints = hints.clone();
                        let editor = editor_for_menu.clone();
                        Some(ContextMenu::build(window, cx, move |mut menu, _, _| {
                            for hint in hints {
                                let label = if hint.is_empty() {
                                    "(private)".to_string()
                                } else {
                                    hint.clone()
                                };
                                let editor = editor.clone();
                                menu = menu.entry(label, None, move |window, cx| {
                                    editor.update(cx, |editor, cx| {
                                        editor.set_text(hint.as_str(), window, cx)
                                    });
                                });
                            }
                            menu
                        }))
                    }),
            )
    }

    fn render_parameters(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let parameters = &self.form.parameters;
        let selected = parameters.selected();
        let toolbar = h_flex()
            .gap_0p5()
            .child(
                IconButton::new("change-signature-add-parameter", IconName::Plus)
                    .shape(IconButtonShape::Square)
                    .icon_size(IconSize::Small)
                    .tooltip(Tooltip::text("Add Parameter"))
                    .on_click(cx.listener(|this, _, window, cx| this.add_parameter(window, cx))),
            )
            .child(
                IconButton::new("change-signature-remove-parameter", IconName::Dash)
                    .shape(IconButtonShape::Square)
                    .icon_size(IconSize::Small)
                    .disabled(selected.is_none())
                    .tooltip(Tooltip::text("Remove Parameter"))
                    .on_click(cx.listener(|this, _, window, cx| this.remove_parameter(window, cx))),
            )
            .child(
                IconButton::new("change-signature-move-up", IconName::ArrowUp)
                    .shape(IconButtonShape::Square)
                    .icon_size(IconSize::Small)
                    .disabled(!parameters.can_move_up())
                    .tooltip(Tooltip::text("Move Up"))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.move_parameter_up(window, cx)),
                    ),
            )
            .child(
                IconButton::new("change-signature-move-down", IconName::ArrowDown)
                    .shape(IconButtonShape::Square)
                    .icon_size(IconSize::Small)
                    .disabled(!parameters.can_move_down())
                    .tooltip(Tooltip::text("Move Down"))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.move_parameter_down(window, cx)),
                    ),
            );

        let header = h_flex()
            .gap_2()
            .px_1()
            .child(column_header("Pattern"))
            .child(column_header("Type"))
            .child(column_header("Default Value"));

        let rows = parameters
            .rows()
            .iter()
            .enumerate()
            .filter_map(|(ix, row)| {
                let editors = self.parameter_editors.get(&row.id)?;
                let id = row.id;
                Some(
                    h_flex()
                        .id(("change-signature-parameter", id))
                        .gap_2()
                        .p_1()
                        .rounded_sm()
                        .when(selected == Some(ix), |this| {
                            this.bg(cx.theme().colors().element_selected)
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.form.select_row(id);
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex_1()
                                .child(render_input(&editors.pattern, true, cx)),
                        )
                        .child(div().flex_1().child(render_input(&editors.ty, true, cx)))
                        .child(div().flex_1().child(render_input(
                            &editors.default_value,
                            row.is_new(),
                            cx,
                        ))),
                )
            });

        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        Label::new("Parameters")
                            .size(LabelSize::Small)
                            .color(Color::Muted),
                    )
                    .child(toolbar),
            )
            .child(header)
            .child(
                v_flex()
                    .id("change-signature-parameters")
                    .max_h(rems(16.))
                    .overflow_y_scroll()
                    .children(rows)
                    .when(parameters.is_empty(), |this| {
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

    fn render_editing(&self, cx: &mut Context<Self>) -> Section {
        let top_row = h_flex()
            .gap_2()
            .when_some(self.visibility_editor.as_ref(), |this, editor| {
                this.child(
                    div()
                        .flex_1()
                        .child(labeled("Visibility", self.render_visibility(editor, cx))),
                )
            })
            .child(
                div()
                    .flex_1()
                    .child(labeled("Name", render_input(&self.name_editor, true, cx))),
            )
            .child(div().flex_1().child(labeled(
                "Return Type",
                render_input(&self.return_type_editor, true, cx),
            )));

        let modifiers = h_flex()
            .gap_3()
            .child(
                Checkbox::new(
                    "change-signature-async",
                    ToggleState::from(self.form.is_async),
                )
                .label("async")
                .on_click(cx.listener(|this, state: &ToggleState, _, cx| {
                    this.set_async(state.selected(), cx)
                })),
            )
            .child(
                Checkbox::new(
                    "change-signature-unsafe",
                    ToggleState::from(self.form.is_unsafe),
                )
                .label("unsafe")
                .on_click(cx.listener(|this, state: &ToggleState, _, cx| {
                    this.set_unsafe(state.selected(), cx)
                })),
            );

        Section::new().child(
            v_flex()
                .gap_3()
                .child(top_row)
                .child(self.render_parameters(cx))
                .child(modifiers)
                .child(labeled("Signature Preview", self.preview.render(cx)))
                .children(render_status_banner(
                    &self.validation,
                    self.apply_error.as_deref(),
                )),
        )
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> ModalFooter {
        let buttons = match &self.stage {
            Stage::Editing => h_flex()
                .gap_1()
                .child(Button::new("change-signature-cancel", "Cancel").on_click(
                    cx.listener(|this, _, window, cx| this.cancel(&menu::Cancel, window, cx)),
                ))
                .child(
                    Button::new("change-signature-refactor", "Refactor")
                        .style(ButtonStyle::Filled)
                        .disabled(!self.validation.can_submit() || self.apply_task.is_some())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.confirm(&menu::Confirm, window, cx)
                        })),
                ),
            Stage::Conflicts(_) => h_flex()
                .gap_1()
                .child(
                    Button::new("change-signature-conflicts-cancel", "Cancel").on_click(
                        cx.listener(|this, _, window, cx| this.cancel(&menu::Cancel, window, cx)),
                    ),
                )
                .child(
                    Button::new("change-signature-conflicts-continue", "Continue")
                        .style(ButtonStyle::Filled)
                        .disabled(self.apply_task.is_some())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.continue_despite_conflicts(window, cx)
                        })),
                ),
        };
        ModalFooter::new().end_slot(buttons)
    }
}

fn column_header(label: &'static str) -> impl IntoElement {
    div().flex_1().child(
        Label::new(label)
            .size(LabelSize::XSmall)
            .color(Color::Muted),
    )
}

impl EventEmitter<DismissEvent> for ChangeSignatureModal {}
impl ModalView for ChangeSignatureModal {}

impl Focusable for ChangeSignatureModal {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.stage {
            Stage::Editing => self.name_editor.focus_handle(cx),
            Stage::Conflicts(_) => self.focus_handle.clone(),
        }
    }
}

impl Render for ChangeSignatureModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (headline, section) = match &self.stage {
            Stage::Editing => ("Change Signature", self.render_editing(cx)),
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
            .key_context("ChangeSignatureModal")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::cancel_editor))
            .elevation_3(cx)
            .w(rems(48.))
            .child(
                Modal::new("change-signature", None)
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

    fn parameter(old_index: Option<u32>, pattern: &str, ty: &str) -> ChangeSignatureParameter {
        ChangeSignatureParameter {
            old_index,
            pattern: pattern.into(),
            ty: ty.into(),
            default_value: String::new(),
        }
    }

    fn data() -> ChangeSignatureData {
        ChangeSignatureData {
            name: "foo".into(),
            visibility: "pub(crate)".into(),
            allows_visibility_change: true,
            visibility_hints: vec![
                "".into(),
                "pub".into(),
                "pub(crate)".into(),
                "pub(super)".into(),
            ],
            return_type: "i32".into(),
            is_async: false,
            is_unsafe: false,
            parameters: vec![
                parameter(Some(0), "a", "u8"),
                parameter(Some(1), "b", "String"),
                parameter(Some(2), "(c, d)", "(i32, i32)"),
            ],
            signature_preview: "pub(crate) fn foo(a: u8, b: String, (c, d): (i32, i32)) -> i32"
                .into(),
        }
    }

    fn old_indices(form: &ChangeSignatureForm) -> Vec<Option<u32>> {
        form.input()
            .parameters
            .iter()
            .map(|parameter| parameter.old_index)
            .collect()
    }

    #[test]
    fn change_signature_visibility_hints_put_current_first_without_duplicates() {
        let data = data();
        assert_eq!(
            visibility_hints(&data.visibility, &data.visibility_hints),
            ["pub(crate)", "", "pub", "pub(super)"]
        );
        assert_eq!(
            visibility_hints("pub(in crate::a)", &[]),
            ["pub(in crate::a)", "", "pub", "pub(crate)", "pub(super)"]
        );
        assert_eq!(
            visibility_hints("", &[]),
            ["", "pub", "pub(crate)", "pub(super)"]
        );
    }

    #[test]
    fn change_signature_unchanged_form_matches_prepared_input() {
        let data = data();
        let form = ChangeSignatureForm::new(&data);
        assert_eq!(form.input(), data.unchanged_input());
        assert_eq!(form.parameters.selected(), Some(0));
    }

    #[test]
    fn change_signature_add_parameter_appends_new_p_n() {
        let mut form = ChangeSignatureForm::new(&data());
        let id = form.add_parameter();
        assert_eq!(form.parameters.selected(), Some(3));
        let row = form.row(id).unwrap();
        assert!(row.is_new());
        assert_eq!(row.parameter, parameter(None, "p3", ""));

        let second = form.add_parameter();
        assert_ne!(id, second);
        assert_eq!(form.row(second).unwrap().parameter.pattern, "p4");
        assert_eq!(old_indices(&form), [Some(0), Some(1), Some(2), None, None]);
    }

    #[test]
    fn change_signature_reorder_preserves_old_index() {
        let mut form = ChangeSignatureForm::new(&data());
        form.parameters.select(2);
        assert!(form.parameters.move_selected_up());
        assert_eq!(form.parameters.selected(), Some(1));
        assert!(form.parameters.move_selected_up());
        assert!(!form.parameters.move_selected_up());
        assert!(!form.parameters.can_move_up());
        assert_eq!(old_indices(&form), [Some(2), Some(0), Some(1)]);

        assert!(form.parameters.move_selected_down());
        assert_eq!(old_indices(&form), [Some(0), Some(2), Some(1)]);
        assert!(form.parameters.move_selected_down());
        assert!(!form.parameters.can_move_down());
        assert!(!form.parameters.move_selected_down());
        assert_eq!(old_indices(&form), [Some(0), Some(1), Some(2)]);

        let input = form.input();
        assert_eq!(input.parameters[2].pattern, "(c, d)");
        assert_eq!(input.parameters[2].ty, "(i32, i32)");
    }

    #[test]
    fn change_signature_remove_selects_next_row() {
        let mut form = ChangeSignatureForm::new(&data());
        form.parameters.select(1);
        let removed = form.parameters.remove_selected().unwrap();
        assert_eq!(removed.parameter.old_index, Some(1));
        assert_eq!(form.parameters.selected(), Some(1));
        assert_eq!(old_indices(&form), [Some(0), Some(2)]);

        form.parameters.remove_selected();
        assert_eq!(form.parameters.selected(), Some(0));
        form.parameters.remove_selected();
        assert_eq!(form.parameters.selected(), None);
        assert!(form.parameters.remove_selected().is_none());

        form.add_parameter();
        assert_eq!(form.input().parameters, [parameter(None, "p0", "")]);
    }

    #[test]
    fn change_signature_edits_follow_rows_across_reorders() {
        let mut form = ChangeSignatureForm::new(&data());
        let new_id = form.add_parameter();
        assert!(form.parameters.move_selected_up());
        assert!(form.parameters.move_selected_up());
        assert!(form.set_parameter_field(new_id, ParameterField::Type, "bool"));
        assert!(form.set_parameter_field(new_id, ParameterField::DefaultValue, "true"));
        assert!(!form.set_parameter_field(new_id, ParameterField::DefaultValue, "true"));
        assert!(form.set_parameter_field(0, ParameterField::Pattern, "x"));
        assert!(!form.set_parameter_field(0, ParameterField::DefaultValue, "1"));
        assert!(!form.set_parameter_field(42, ParameterField::Pattern, "y"));

        let input = form.input();
        assert_eq!(
            input.parameters,
            [
                parameter(Some(0), "x", "u8"),
                ChangeSignatureParameter {
                    default_value: "true".into(),
                    ..parameter(None, "p3", "bool")
                },
                parameter(Some(1), "b", "String"),
                parameter(Some(2), "(c, d)", "(i32, i32)"),
            ]
        );
    }

    #[test]
    fn change_signature_select_row_by_id() {
        let mut form = ChangeSignatureForm::new(&data());
        form.select_row(2);
        assert_eq!(form.parameters.selected(), Some(2));
        form.parameters.move_selected_up();
        form.select_row(2);
        assert_eq!(form.parameters.selected(), Some(1));
        form.select_row(99);
        assert_eq!(form.parameters.selected(), Some(1));
    }

    #[test]
    fn change_signature_validation_error_display() {
        let mut validation = ValidationState::valid();
        assert!(validation.can_submit());
        validation.invalidate();
        assert!(!validation.can_submit());

        let preview = validation.update(Ok(RefactoringValidateResult {
            valid: false,
            error: Some("Function name must be a valid Rust identifier".into()),
            signature_preview: None,
            warning: None,
        }));
        assert_eq!(preview, None);
        assert!(!validation.can_submit());
        assert_eq!(
            validation.error.as_deref(),
            Some("Function name must be a valid Rust identifier")
        );
        assert_eq!(
            status_message(&validation, None),
            Some((
                Severity::Error,
                "Function name must be a valid Rust identifier"
            ))
        );

        validation.invalidate();
        validation.update(Ok(RefactoringValidateResult {
            valid: false,
            error: None,
            signature_preview: None,
            warning: None,
        }));
        assert_eq!(validation.error.as_deref(), Some("Invalid input"));

        validation.invalidate();
        let preview = validation.update(Ok(RefactoringValidateResult {
            valid: true,
            error: None,
            signature_preview: Some("fn bar(a: u8)".into()),
            warning: Some("Function is used in macros".into()),
        }));
        assert_eq!(preview.as_deref(), Some("fn bar(a: u8)"));
        assert!(validation.can_submit());
        assert_eq!(validation.error, None);
        assert_eq!(
            validation.warning.as_deref(),
            Some("Function is used in macros")
        );
        assert_eq!(
            status_message(&validation, None),
            Some((Severity::Warning, "Function is used in macros"))
        );

        validation.invalidate();
        validation.update(Err(anyhow::anyhow!("server crashed")));
        assert!(!validation.can_submit());
        assert_eq!(
            validation.error.as_deref(),
            Some("Validation failed: server crashed")
        );

        let clean = ValidationState::valid();
        assert_eq!(status_message(&clean, None), None);
        assert_eq!(
            status_message(&clean, Some("apply failed")),
            Some((Severity::Error, "apply failed"))
        );
    }

    #[test]
    fn change_signature_serialized_payloads() {
        let mut form = ChangeSignatureForm::new(&data());
        form.name = "bar".into();
        form.visibility = " pub ".into();
        form.return_type = "  ".into();
        form.is_async = true;
        form.parameters.select(0);
        form.parameters.move_selected_down();
        form.parameters.select(2);
        form.parameters.remove_selected();
        let id = form.add_parameter();
        form.set_parameter_field(id, ParameterField::Type, "&str");
        form.set_parameter_field(id, ParameterField::DefaultValue, "\"x\"");

        let apply = serde_json::to_value(form.apply_params("session-1", false)).unwrap();
        assert_eq!(
            apply,
            json!({
                "sessionId": "session-1",
                "input": {
                    "kind": "changeSignature",
                    "name": "bar",
                    "visibility": "pub",
                    "returnType": "",
                    "isAsync": true,
                    "isUnsafe": false,
                    "parameters": [
                        { "oldIndex": 1, "pattern": "b", "ty": "String", "defaultValue": "" },
                        { "oldIndex": 0, "pattern": "a", "ty": "u8", "defaultValue": "" },
                        { "oldIndex": null, "pattern": "p2", "ty": "&str", "defaultValue": "\"x\"" },
                    ],
                },
                "forceIgnoreConflicts": false,
            })
        );

        let forced = serde_json::to_value(form.apply_params("session-1", true)).unwrap();
        assert_eq!(forced["forceIgnoreConflicts"], json!(true));

        let validate = serde_json::to_value(form.validate_params("session-1")).unwrap();
        assert_eq!(validate["sessionId"], json!("session-1"));
        assert_eq!(validate["input"], apply["input"]);
    }

    #[test]
    fn change_signature_keeps_visibility_when_it_cannot_change() {
        let mut data = data();
        data.allows_visibility_change = false;
        let mut form = ChangeSignatureForm::new(&data);
        form.visibility = "pub".into();
        assert_eq!(form.input().visibility, "pub(crate)");
    }

    #[test]
    fn change_signature_apply_outcomes() {
        let result = |status, conflicts: Vec<String>, error: Option<&str>| RefactoringApplyResult {
            status,
            next_step: None,
            conflicts,
            next_selection: None,
            linked_edit_ranges: Vec::new(),
            error: error.map(Into::into),
        };
        assert_eq!(
            ApplyOutcome::new(Ok(result(
                RefactoringApplyStatus::Applied,
                Vec::new(),
                None
            ))),
            ApplyOutcome::Applied
        );
        let conflict = "Function `foo` is private and will become inaccessible".to_string();
        assert_eq!(
            ApplyOutcome::new(Ok(result(
                RefactoringApplyStatus::Conflicts,
                vec![conflict.clone()],
                None
            ))),
            ApplyOutcome::Conflicts(vec![conflict])
        );
        assert_eq!(
            ApplyOutcome::new(Ok(result(
                RefactoringApplyStatus::Error,
                Vec::new(),
                Some("boom")
            ))),
            ApplyOutcome::Failed("boom".into())
        );
        assert!(matches!(
            ApplyOutcome::new(Err(anyhow::anyhow!("closed"))),
            ApplyOutcome::Failed(message) if message.contains("closed")
        ));

        let parsed: RefactoringApplyResult = serde_json::from_value(json!({
            "status": "conflicts",
            "nextStep": null,
            "conflicts": ["a", "b"],
            "linkedEditRanges": [],
            "error": null,
        }))
        .unwrap();
        assert_eq!(
            ApplyOutcome::new(Ok(parsed)),
            ApplyOutcome::Conflicts(vec!["a".into(), "b".into()])
        );
    }
}
