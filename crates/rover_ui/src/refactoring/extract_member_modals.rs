//! Extract Trait and Extract Struct Fields modals.
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractTrait/RsExtractTraitHandler.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractStructFields/ui.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/RsMemberSelectionPanel.kt

use std::time::Duration;

use anyhow::Result;
use editor::{Editor, EditorEvent};
use gpui::{
    AnyWindowHandle, App, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Subscription,
    Task, WeakEntity, Window,
};
use ui::{Modal, ModalFooter, ModalHeader, Section, prelude::*};
use workspace::{ModalView, Workspace};

use super::{
    change_signature_modal::{
        ApplyOutcome, VALIDATION_DEBOUNCE, ValidationState, labeled, render_conflicts,
        render_input, render_status_banner, single_line_editor,
    },
    choosers::{SelectionHandoff, hand_off_selection},
    member_chooser_modal::{MemberSelection, render_member_row},
};
use crate::{
    RoverClient,
    protocol::{
        self, ExtractStructFieldsData, ExtractStructFieldsInput, ExtractTraitData,
        ExtractTraitInput, RefactoringApplyParams, RefactoringApplyResult, RefactoringUserInput,
        RefactoringValidateParams, RefactoringValidateResult,
    },
};

pub const INVALID_STRUCT_NAME: &str = "Invalid struct name";

/// The trait being extracted, as edited in the modal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractTraitForm {
    pub name: String,
    pub members: MemberSelection,
}

impl ExtractTraitForm {
    pub fn new(data: &ExtractTraitData) -> Self {
        Self {
            name: data.suggested_name.clone(),
            members: MemberSelection::new(data.members.iter().map(Into::into).collect()),
        }
    }

    pub fn has_name(&self) -> bool {
        !self.name.trim().is_empty()
    }

    /// The trait can be extracted once the server accepted its name and a member is checked.
    pub fn can_extract(&self, validation: &ValidationState) -> bool {
        self.has_name() && validation.can_submit() && self.members.has_selection()
    }

    pub fn input(&self) -> ExtractTraitInput {
        ExtractTraitInput {
            name: self.name.trim().to_string(),
            selected: self.members.selected_ids(),
        }
    }

    pub fn validate_params(&self, session_id: &str) -> RefactoringValidateParams {
        RefactoringValidateParams {
            session_id: session_id.to_string(),
            input: RefactoringUserInput::ExtractTrait(self.input()),
        }
    }

    pub fn apply_params(
        &self,
        session_id: &str,
        force_ignore_conflicts: bool,
    ) -> RefactoringApplyParams {
        RefactoringApplyParams {
            session_id: session_id.to_string(),
            input: RefactoringUserInput::ExtractTrait(self.input()),
            force_ignore_conflicts,
        }
    }
}

/// The name of the struct that receives the extracted fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractStructFieldsForm {
    pub name: String,
}

impl ExtractStructFieldsForm {
    pub fn new(data: &ExtractStructFieldsData) -> Self {
        Self {
            name: data.suggested_name.clone(),
        }
    }

    pub fn has_name(&self) -> bool {
        !self.name.trim().is_empty()
    }

    pub fn input(&self) -> ExtractStructFieldsInput {
        ExtractStructFieldsInput {
            name: self.name.trim().to_string(),
        }
    }

    pub fn validate_params(&self, session_id: &str) -> RefactoringValidateParams {
        RefactoringValidateParams {
            session_id: session_id.to_string(),
            input: RefactoringUserInput::ExtractStructFields(self.input()),
        }
    }

    pub fn apply_params(
        &self,
        session_id: &str,
        force_ignore_conflicts: bool,
    ) -> RefactoringApplyParams {
        RefactoringApplyParams {
            session_id: session_id.to_string(),
            input: RefactoringUserInput::ExtractStructFields(self.input()),
            force_ignore_conflicts,
        }
    }
}

/// Reports a rejected struct name as "Invalid struct name" unless the server explains why.
pub fn struct_name_validation(
    result: Result<RefactoringValidateResult>,
) -> Result<RefactoringValidateResult> {
    result.map(|mut result| {
        if !result.valid && result.error.is_none() {
            result.error = Some(INVALID_STRUCT_NAME.to_string());
        }
        result
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    Editing,
    Conflicts(Vec<String>),
}

fn name_editor(text: &str, window: &mut Window, cx: &mut App) -> Entity<Editor> {
    let editor = single_line_editor(text, window, cx);
    editor.update(cx, |editor, cx| {
        editor.select_all(&Default::default(), window, cx)
    });
    editor
}

fn render_footer<V: 'static>(
    id: &'static str,
    confirm_label: &'static str,
    stage: &Stage,
    confirm_enabled: bool,
    cancel: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    confirm: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> ModalFooter {
    let (confirm_label, confirm_enabled) = match stage {
        Stage::Editing => (confirm_label, confirm_enabled),
        Stage::Conflicts(_) => ("Continue", true),
    };
    ModalFooter::new().end_slot(
        h_flex()
            .gap_1()
            .child(
                Button::new((id, 0usize), "Cancel")
                    .on_click(cx.listener(move |this, _, window, cx| cancel(this, window, cx))),
            )
            .child(
                Button::new((id, 1usize), confirm_label)
                    .style(ButtonStyle::Filled)
                    .disabled(!confirm_enabled)
                    .on_click(cx.listener(move |this, _, window, cx| confirm(this, window, cx))),
            ),
    )
}

/// Asks for the name of a new trait and the members that move into it.
pub struct ExtractTraitModal {
    client: RoverClient,
    session_id: String,
    workspace: WeakEntity<Workspace>,
    editor: Option<WeakEntity<Editor>>,
    window: AnyWindowHandle,
    form: ExtractTraitForm,
    name_editor: Entity<Editor>,
    validation: ValidationState,
    apply_error: Option<String>,
    stage: Stage,
    submit_after_validation: bool,
    focus_handle: FocusHandle,
    validation_task: Option<Task<()>>,
    apply_task: Option<Task<()>>,
    _subscription: Subscription,
}

impl ExtractTraitModal {
    pub fn toggle(
        workspace: &mut Workspace,
        client: RoverClient,
        session_id: String,
        data: ExtractTraitData,
        editor: Option<Entity<Editor>>,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let weak_workspace = workspace.weak_handle();
        let editor = editor.map(|editor| editor.downgrade());
        workspace.toggle_modal(window, cx, |window, cx| {
            Self::new(client, session_id, data, weak_workspace, editor, window, cx)
        });
    }

    pub fn new(
        client: RoverClient,
        session_id: String,
        data: ExtractTraitData,
        workspace: WeakEntity<Workspace>,
        editor: Option<WeakEntity<Editor>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let form = ExtractTraitForm::new(&data);
        let name_editor = name_editor(&form.name, window, cx);
        let subscription = cx.subscribe(&name_editor, |this, editor, event, cx| {
            if matches!(event, EditorEvent::BufferEdited) {
                this.form.name = editor.read(cx).text(cx);
                this.input_changed(VALIDATION_DEBOUNCE, cx);
            }
        });
        let mut this = Self {
            client,
            session_id,
            workspace,
            editor,
            window: window.window_handle(),
            form,
            name_editor,
            validation: ValidationState::default(),
            apply_error: None,
            stage: Stage::Editing,
            submit_after_validation: false,
            focus_handle: cx.focus_handle(),
            validation_task: None,
            apply_task: None,
            _subscription: subscription,
        };
        this.input_changed(Duration::ZERO, cx);
        this
    }

    pub fn form(&self) -> &ExtractTraitForm {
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
            this.update(cx, |this, cx| {
                this.validation_task = None;
                this.validation.update(result);
                if std::mem::take(&mut this.submit_after_validation)
                    && this.form.can_extract(&this.validation)
                {
                    this.apply(false, cx);
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn set_member_selected(&mut self, id: u32, selected: bool, cx: &mut Context<Self>) {
        if self.form.members.set_selected(id, selected) {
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
        let workspace = self.workspace.clone();
        let editor = self.editor.clone();
        let window = self.window;
        self.apply_task = Some(cx.spawn(async move |this, cx| {
            let result = request.await;
            let handoff = this
                .update(cx, |this, cx| this.finish_apply(result, cx))
                .ok()
                .flatten();
            if let Some(handoff) = handoff {
                window
                    .update(cx, |_, window, cx| {
                        hand_off_selection(workspace, editor, handoff, window, cx)
                    })
                    .ok();
            }
        }));
        cx.notify();
    }

    /// Returns where the selection goes once the refactoring has been applied.
    fn finish_apply(
        &mut self,
        result: Result<RefactoringApplyResult>,
        cx: &mut Context<Self>,
    ) -> Option<SelectionHandoff> {
        self.apply_task = None;
        let handoff = result.as_ref().ok().and_then(SelectionHandoff::from_result);
        cx.notify();
        match ApplyOutcome::new(result) {
            ApplyOutcome::Applied => {
                cx.emit(DismissEvent);
                return handoff;
            }
            ApplyOutcome::Conflicts(conflicts) => self.stage = Stage::Conflicts(conflicts),
            ApplyOutcome::Failed(error) => {
                self.stage = Stage::Editing;
                self.apply_error = Some(error);
            }
        }
        None
    }

    fn confirm(&mut self, _: &menu::Confirm, window: &mut Window, cx: &mut Context<Self>) {
        match self.stage {
            Stage::Editing => {
                if !self.form.members.has_selection() || !self.form.has_name() {
                    return;
                }
                if self.validation.pending {
                    self.submit_after_validation = true;
                    self.schedule_validation(Duration::ZERO, cx);
                } else if self.form.can_extract(&self.validation) {
                    self.apply(false, cx);
                }
            }
            Stage::Conflicts(_) => {
                self.stage = Stage::Editing;
                window.focus(&self.name_editor.focus_handle(cx), cx);
                self.apply(true, cx);
            }
        }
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

    fn render_members(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.form.members.members().iter().map(|member| {
            let id = member.id;
            let this = cx.entity().downgrade();
            render_member_row(
                "extract-trait-member",
                member,
                move |state, _, cx| {
                    this.update(cx, |this, cx| {
                        this.set_member_selected(id, state.selected(), cx)
                    })
                    .ok();
                },
                cx,
            )
        });
        v_flex()
            .id("extract-trait-members")
            .min_h(rems(8.))
            .max_h(rems(20.))
            .p_1()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().colors().border_variant)
            .overflow_y_scroll()
            .children(rows)
    }

    fn render_editing(&self, cx: &mut Context<Self>) -> Section {
        Section::new().child(
            v_flex()
                .gap_3()
                .child(labeled(
                    "Trait name:",
                    render_input(&self.name_editor, true, cx),
                ))
                .child(labeled("Members to form trait", self.render_members(cx)))
                .children(render_status_banner(
                    &self.validation,
                    self.apply_error.as_deref(),
                )),
        )
    }
}

impl EventEmitter<DismissEvent> for ExtractTraitModal {}
impl ModalView for ExtractTraitModal {}

impl Focusable for ExtractTraitModal {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.stage {
            Stage::Editing => self.name_editor.focus_handle(cx),
            Stage::Conflicts(_) => self.focus_handle.clone(),
        }
    }
}

impl Render for ExtractTraitModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (headline, section) = match &self.stage {
            Stage::Editing => ("Extract Trait", self.render_editing(cx)),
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
        let confirm_enabled = self.form.can_extract(&self.validation) && self.apply_task.is_none();
        let footer = render_footer(
            "extract-trait-footer",
            "Extract",
            &self.stage,
            confirm_enabled,
            |this: &mut Self, window, cx| this.cancel(&menu::Cancel, window, cx),
            |this: &mut Self, window, cx| this.confirm(&menu::Confirm, window, cx),
            cx,
        );
        v_flex()
            .key_context("ExtractTraitModal")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::cancel_editor))
            .elevation_3(cx)
            .w(rems(34.))
            .child(
                Modal::new("extract-trait", None)
                    .header(ModalHeader::new().headline(headline))
                    .section(section)
                    .footer(footer),
            )
    }
}

/// Asks for the name of the struct that the selected fields are extracted into.
pub struct ExtractStructFieldsModal {
    client: RoverClient,
    session_id: String,
    workspace: WeakEntity<Workspace>,
    editor: Option<WeakEntity<Editor>>,
    window: AnyWindowHandle,
    form: ExtractStructFieldsForm,
    name_editor: Entity<Editor>,
    validation: ValidationState,
    apply_error: Option<String>,
    stage: Stage,
    submit_after_validation: bool,
    focus_handle: FocusHandle,
    validation_task: Option<Task<()>>,
    apply_task: Option<Task<()>>,
    _subscription: Subscription,
}

impl ExtractStructFieldsModal {
    pub fn toggle(
        workspace: &mut Workspace,
        client: RoverClient,
        session_id: String,
        data: ExtractStructFieldsData,
        editor: Option<Entity<Editor>>,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let weak_workspace = workspace.weak_handle();
        let editor = editor.map(|editor| editor.downgrade());
        workspace.toggle_modal(window, cx, |window, cx| {
            Self::new(client, session_id, data, weak_workspace, editor, window, cx)
        });
    }

    pub fn new(
        client: RoverClient,
        session_id: String,
        data: ExtractStructFieldsData,
        workspace: WeakEntity<Workspace>,
        editor: Option<WeakEntity<Editor>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let form = ExtractStructFieldsForm::new(&data);
        let name_editor = name_editor(&form.name, window, cx);
        let subscription = cx.subscribe(&name_editor, |this, editor, event, cx| {
            if matches!(event, EditorEvent::BufferEdited) {
                this.form.name = editor.read(cx).text(cx);
                this.input_changed(VALIDATION_DEBOUNCE, cx);
            }
        });
        let mut this = Self {
            client,
            session_id,
            workspace,
            editor,
            window: window.window_handle(),
            form,
            name_editor,
            validation: ValidationState::default(),
            apply_error: None,
            stage: Stage::Editing,
            submit_after_validation: false,
            focus_handle: cx.focus_handle(),
            validation_task: None,
            apply_task: None,
            _subscription: subscription,
        };
        this.input_changed(Duration::ZERO, cx);
        this
    }

    pub fn form(&self) -> &ExtractStructFieldsForm {
        &self.form
    }

    pub fn validation(&self) -> &ValidationState {
        &self.validation
    }

    fn can_extract(&self) -> bool {
        self.form.has_name() && self.validation.can_submit()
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
            let result = struct_name_validation(request.await);
            this.update(cx, |this, cx| {
                this.validation_task = None;
                this.validation.update(result);
                if std::mem::take(&mut this.submit_after_validation) && this.can_extract() {
                    this.apply(false, cx);
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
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
        let workspace = self.workspace.clone();
        let editor = self.editor.clone();
        let window = self.window;
        self.apply_task = Some(cx.spawn(async move |this, cx| {
            let result = request.await;
            let handoff = this
                .update(cx, |this, cx| this.finish_apply(result, cx))
                .ok()
                .flatten();
            if let Some(handoff) = handoff {
                window
                    .update(cx, |_, window, cx| {
                        hand_off_selection(workspace, editor, handoff, window, cx)
                    })
                    .ok();
            }
        }));
        cx.notify();
    }

    /// Returns where the selection goes once the refactoring has been applied.
    fn finish_apply(
        &mut self,
        result: Result<RefactoringApplyResult>,
        cx: &mut Context<Self>,
    ) -> Option<SelectionHandoff> {
        self.apply_task = None;
        let handoff = result.as_ref().ok().and_then(SelectionHandoff::from_result);
        cx.notify();
        match ApplyOutcome::new(result) {
            ApplyOutcome::Applied => {
                cx.emit(DismissEvent);
                return handoff;
            }
            ApplyOutcome::Conflicts(conflicts) => self.stage = Stage::Conflicts(conflicts),
            ApplyOutcome::Failed(error) => {
                self.stage = Stage::Editing;
                self.apply_error = Some(error);
            }
        }
        None
    }

    fn confirm(&mut self, _: &menu::Confirm, window: &mut Window, cx: &mut Context<Self>) {
        match self.stage {
            Stage::Editing => {
                if !self.form.has_name() {
                    return;
                }
                if self.validation.pending {
                    self.submit_after_validation = true;
                    self.schedule_validation(Duration::ZERO, cx);
                } else if self.can_extract() {
                    self.apply(false, cx);
                }
            }
            Stage::Conflicts(_) => {
                self.stage = Stage::Editing;
                window.focus(&self.name_editor.focus_handle(cx), cx);
                self.apply(true, cx);
            }
        }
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
}

impl EventEmitter<DismissEvent> for ExtractStructFieldsModal {}
impl ModalView for ExtractStructFieldsModal {}

impl Focusable for ExtractStructFieldsModal {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.stage {
            Stage::Editing => self.name_editor.focus_handle(cx),
            Stage::Conflicts(_) => self.focus_handle.clone(),
        }
    }
}

impl Render for ExtractStructFieldsModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (headline, section) = match &self.stage {
            Stage::Editing => (
                "Enter Name For the New Struct",
                Section::new().child(
                    v_flex()
                        .gap_3()
                        .child(labeled(
                            "Struct name",
                            render_input(&self.name_editor, true, cx),
                        ))
                        .children(render_status_banner(
                            &self.validation,
                            self.apply_error.as_deref(),
                        )),
                ),
            ),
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
        let confirm_enabled = self.can_extract() && self.apply_task.is_none();
        let footer = render_footer(
            "extract-struct-fields-footer",
            "OK",
            &self.stage,
            confirm_enabled,
            |this: &mut Self, window, cx| this.cancel(&menu::Cancel, window, cx),
            |this: &mut Self, window, cx| this.confirm(&menu::Confirm, window, cx),
            cx,
        );
        v_flex()
            .key_context("ExtractStructFieldsModal")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::cancel_editor))
            .elevation_3(cx)
            .w(rems(28.))
            .child(
                Modal::new("extract-struct-fields", None)
                    .header(ModalHeader::new().headline(headline))
                    .section(section)
                    .footer(footer),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{ExtractTraitMember, IconKind};
    use serde_json::json;

    fn member(id: u32, label: &str, selected: bool) -> ExtractTraitMember {
        ExtractTraitMember {
            id,
            label: label.into(),
            icon_kind: Some(IconKind::Method),
            selected,
        }
    }

    fn trait_data() -> ExtractTraitData {
        ExtractTraitData {
            suggested_name: String::new(),
            members: vec![
                member(0, "fn foo(&self)", false),
                member(1, "fn bar(&self) -> i32", false),
                member(2, "const C: u8", false),
            ],
        }
    }

    fn validated(valid: bool) -> ValidationState {
        let mut validation = ValidationState::pending();
        validation.update(Ok(RefactoringValidateResult {
            valid,
            error: None,
            signature_preview: None,
            warning: None,
        }));
        validation
    }

    #[test]
    fn extract_member_trait_requires_name_and_member() {
        let mut form = ExtractTraitForm::new(&trait_data());
        assert!(!form.has_name());
        assert!(!form.members.has_selection());
        assert!(!form.can_extract(&validated(true)));

        form.name = "Shape".into();
        assert!(!form.can_extract(&validated(true)));
        assert!(form.members.toggle(1));
        assert!(form.can_extract(&validated(true)));
        assert!(!form.can_extract(&validated(false)));
        assert!(!form.can_extract(&ValidationState::pending()));

        assert!(form.members.toggle(1));
        assert!(!form.can_extract(&validated(true)));
    }

    #[test]
    fn extract_member_trait_selection_toggles() {
        let mut data = trait_data();
        data.members[2].selected = true;
        let mut form = ExtractTraitForm::new(&data);
        assert_eq!(form.members.selected_ids(), [2]);
        assert!(form.members.set_selected(0, true));
        assert!(!form.members.set_selected(0, true));
        assert!(!form.members.set_selected(9, true));
        assert_eq!(form.members.selected_ids(), [0, 2]);
        assert!(form.members.set_all(true));
        assert_eq!(form.members.selected_ids(), [0, 1, 2]);
    }

    #[test]
    fn extract_member_trait_payloads() {
        let mut form = ExtractTraitForm::new(&trait_data());
        form.name = " Shape ".into();
        form.members.set_selected(2, true);
        form.members.set_selected(0, true);
        let apply = serde_json::to_value(form.apply_params("s-4", false)).unwrap();
        assert_eq!(
            apply,
            json!({
                "sessionId": "s-4",
                "input": { "kind": "extractTrait", "name": "Shape", "selected": [0, 2] },
                "forceIgnoreConflicts": false,
            })
        );
        let validate = serde_json::to_value(form.validate_params("s-4")).unwrap();
        assert_eq!(
            validate,
            json!({ "sessionId": "s-4", "input": apply["input"] })
        );
    }

    #[test]
    fn extract_member_struct_fields_validation() {
        let form = ExtractStructFieldsForm::new(&ExtractStructFieldsData::default());
        assert!(!form.has_name());

        let mut validation = ValidationState::pending();
        validation.update(struct_name_validation(Ok(RefactoringValidateResult {
            valid: false,
            error: None,
            signature_preview: None,
            warning: None,
        })));
        assert_eq!(validation.error.as_deref(), Some(INVALID_STRUCT_NAME));
        assert!(!validation.can_submit());

        validation.update(struct_name_validation(Ok(RefactoringValidateResult {
            valid: false,
            error: Some("`fn` is a keyword".into()),
            signature_preview: None,
            warning: None,
        })));
        assert_eq!(validation.error.as_deref(), Some("`fn` is a keyword"));

        validation.update(struct_name_validation(Ok(RefactoringValidateResult {
            valid: true,
            error: None,
            signature_preview: None,
            warning: None,
        })));
        assert!(validation.can_submit());
        assert_eq!(validation.error, None);
    }

    #[test]
    fn extract_member_struct_fields_payloads() {
        let form = ExtractStructFieldsForm::new(&ExtractStructFieldsData {
            suggested_name: " Position ".into(),
        });
        assert!(form.has_name());
        assert_eq!(
            serde_json::to_value(form.apply_params("s-5", true)).unwrap(),
            json!({
                "sessionId": "s-5",
                "input": { "kind": "extractStructFields", "name": "Position" },
                "forceIgnoreConflicts": true,
            })
        );
        assert_eq!(
            serde_json::to_value(form.validate_params("s-5")).unwrap(),
            json!({
                "sessionId": "s-5",
                "input": { "kind": "extractStructFields", "name": "Position" },
            })
        );
    }
}
