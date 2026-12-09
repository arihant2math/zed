//! Move Files and Directories modal.
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/RsMoveFilesOrDirectoriesDialog.kt

use std::{ops::Range, time::Duration};

use anyhow::Result;
use db::kvp::KeyValueStore;
use editor::{Editor, EditorEvent, SelectionEffects};
use gpui::{
    App, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, PathPromptOptions,
    Subscription, Task, Window,
};
use multi_buffer::MultiBufferOffset;
use ui::{Checkbox, Modal, ModalFooter, ModalHeader, Section, ToggleState, Tooltip, prelude::*};
use util::ResultExt as _;
use workspace::{ModalView, Workspace};

use super::change_signature_modal::{
    ApplyOutcome, VALIDATION_DEBOUNCE, ValidationState, labeled, render_input,
    render_status_banner, single_line_editor,
};
use super::move_items_modal::render_conflict_list;
use crate::{
    RoverClient,
    protocol::{
        self, MoveFileEntry, MoveFilesData, MoveFilesInput, RefactoringApplyParams,
        RefactoringUserInput, RefactoringValidateParams, RefactoringValidateResult,
    },
};

const SEARCH_FOR_REFERENCES_KEY: &str = "rover_move_files_search_for_references";

pub const NO_OWNING_MODULE_PROMPT: &str =
    "File will not be included in module tree after move. Continue?";

/// The line describing what is being moved.
pub fn summary(files: &[MoveFileEntry]) -> String {
    match files {
        [entry] if entry.is_directory => format!("Move directory {}", entry.name),
        [entry] => format!("Move file {}", entry.name),
        _ if files.iter().all(|entry| !entry.is_directory) => {
            format!("Move {} files", files.len())
        }
        _ if files.iter().all(|entry| entry.is_directory) => {
            format!("Move {} directories", files.len())
        }
        _ => format!("Move {} items", files.len()),
    }
}

/// The byte range of the last path component, selected initially when the directory has a
/// parent.
pub fn last_component_selection(path: &str) -> Option<Range<usize>> {
    let separator = path.rfind(['/', '\\'])?;
    (separator > 0 && separator + 1 < path.len()).then(|| separator + 1..path.len())
}

/// What the user still has to confirm before the move can be applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confirmation {
    None,
    /// The target directory is not owned by any module of the crate, so references can't be
    /// updated.
    NoOwningModule,
}

/// The move as edited in the modal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveFilesForm {
    pub files: Vec<MoveFileEntry>,
    pub target_dir: String,
    pub search_for_references: bool,
}

impl MoveFilesForm {
    pub fn new(data: &MoveFilesData, search_for_references: bool) -> Self {
        Self {
            files: data.files.clone(),
            target_dir: data.initial_target_dir.clone(),
            search_for_references,
        }
    }

    pub fn has_target(&self) -> bool {
        !self.target_dir.trim().is_empty()
    }

    /// Whether applying the move, given the latest validation, needs a confirmation first.
    pub fn confirmation(&self, validation: &ValidationState) -> Confirmation {
        if self.search_for_references && validation.warning.is_some() {
            Confirmation::NoOwningModule
        } else {
            Confirmation::None
        }
    }

    pub fn input(&self) -> MoveFilesInput {
        MoveFilesInput {
            target_dir: self.target_dir.trim().to_string(),
            search_for_references: self.search_for_references,
        }
    }

    pub fn validate_params(&self, session_id: &str) -> RefactoringValidateParams {
        RefactoringValidateParams {
            session_id: session_id.to_string(),
            input: RefactoringUserInput::MoveFiles(self.input()),
        }
    }

    pub fn apply_params(
        &self,
        session_id: &str,
        force_ignore_conflicts: bool,
    ) -> RefactoringApplyParams {
        RefactoringApplyParams {
            session_id: session_id.to_string(),
            input: RefactoringUserInput::MoveFiles(self.input()),
            force_ignore_conflicts,
        }
    }
}

fn load_search_for_references(cx: &App) -> bool {
    KeyValueStore::global(cx)
        .read_kvp(SEARCH_FOR_REFERENCES_KEY)
        .log_err()
        .flatten()
        .is_none_or(|value| value != "false")
}

fn save_search_for_references(value: bool, cx: &App) {
    let store = KeyValueStore::global(cx);
    db::write_and_log(cx, move || async move {
        store
            .write_kvp(SEARCH_FOR_REFERENCES_KEY.to_string(), value.to_string())
            .await
    });
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    Editing,
    ConfirmNoOwningModule,
    Conflicts(Vec<String>),
}

/// Asks for the directory Rust files or module directories should be moved to.
pub struct MoveFilesModal {
    client: RoverClient,
    session_id: String,
    form: MoveFilesForm,
    target_editor: Entity<Editor>,
    validation: ValidationState,
    apply_error: Option<String>,
    stage: Stage,
    submit_after_validation: bool,
    focus_handle: FocusHandle,
    validation_task: Option<Task<()>>,
    apply_task: Option<Task<()>>,
    browse_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl MoveFilesModal {
    pub fn toggle(
        workspace: &mut Workspace,
        client: RoverClient,
        session_id: String,
        data: MoveFilesData,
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
        data: MoveFilesData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let form = MoveFilesForm::new(&data, load_search_for_references(cx));
        let target_editor = single_line_editor(&form.target_dir, window, cx);
        if let Some(selection) = last_component_selection(&form.target_dir) {
            target_editor.update(cx, |editor, cx| {
                editor.change_selections(SelectionEffects::no_scroll(), window, cx, |selections| {
                    selections.select_ranges([
                        MultiBufferOffset(selection.start)..MultiBufferOffset(selection.end)
                    ])
                });
            });
        }
        let subscriptions = vec![cx.subscribe(&target_editor, |this, editor, event, cx| {
            if matches!(event, EditorEvent::BufferEdited) {
                this.form.target_dir = editor.read(cx).text(cx);
                this.input_changed(VALIDATION_DEBOUNCE, cx);
            }
        })];

        let mut this = Self {
            client,
            session_id,
            form,
            target_editor,
            validation: ValidationState::default(),
            apply_error: None,
            stage: Stage::Editing,
            submit_after_validation: false,
            focus_handle: cx.focus_handle(),
            validation_task: None,
            apply_task: None,
            browse_task: None,
            _subscriptions: subscriptions,
        };
        this.input_changed(Duration::ZERO, cx);
        this
    }

    pub fn form(&self) -> &MoveFilesForm {
        &self.form
    }

    pub fn validation(&self) -> &ValidationState {
        &self.validation
    }

    fn input_changed(&mut self, delay: Duration, cx: &mut Context<Self>) {
        self.apply_error = None;
        if self.form.has_target() {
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
        self.validation.update(result);
        if std::mem::take(&mut self.submit_after_validation) && self.validation.can_submit() {
            self.submit(cx);
        }
        cx.notify();
    }

    fn set_search_for_references(&mut self, value: bool, cx: &mut Context<Self>) {
        if self.form.search_for_references != value {
            self.form.search_for_references = value;
            save_search_for_references(value, cx);
            self.input_changed(Duration::ZERO, cx);
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        match self.form.confirmation(&self.validation) {
            Confirmation::None => self.apply(false, cx),
            Confirmation::NoOwningModule => {
                self.stage = Stage::ConfirmNoOwningModule;
                cx.notify();
            }
        }
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.browse_task.is_some() {
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Select Target Directory".into()),
        });
        self.browse_task = Some(cx.spawn_in(window, async move |this, cx| {
            let path = paths
                .await
                .ok()
                .and_then(Result::ok)
                .flatten()
                .and_then(|mut paths| paths.pop());
            this.update_in(cx, |this, window, cx| {
                this.browse_task = None;
                if let Some(path) = path {
                    let path = path.to_string_lossy().into_owned();
                    this.target_editor
                        .update(cx, |editor, cx| editor.set_text(path, window, cx));
                }
                window.focus(&this.target_editor.focus_handle(cx), cx);
            })
            .ok();
        }));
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

    fn back_to_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stage = Stage::Editing;
        window.focus(&self.target_editor.focus_handle(cx), cx);
        cx.notify();
    }

    fn confirm(&mut self, _: &menu::Confirm, window: &mut Window, cx: &mut Context<Self>) {
        match self.stage {
            Stage::Editing => {
                if self.validation.pending {
                    self.submit_after_validation = true;
                    self.schedule_validation(Duration::ZERO, cx);
                } else if self.validation.can_submit() {
                    self.submit(cx);
                }
            }
            Stage::ConfirmNoOwningModule => {
                self.back_to_editing(window, cx);
                self.apply(false, cx);
            }
            Stage::Conflicts(_) => {
                self.back_to_editing(window, cx);
                self.apply(true, cx);
            }
        }
    }

    fn cancel(&mut self, _: &menu::Cancel, window: &mut Window, cx: &mut Context<Self>) {
        match self.stage {
            Stage::Editing => cx.emit(DismissEvent),
            Stage::ConfirmNoOwningModule | Stage::Conflicts(_) => self.back_to_editing(window, cx),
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

    fn render_summary(&self) -> impl IntoElement {
        let files = &self.form.files;
        v_flex()
            .gap_1()
            .child(Label::new(summary(files)))
            .when(files.len() > 1, |this| {
                this.child(
                    v_flex()
                        .id("move-files-entries")
                        .max_h(rems(8.))
                        .overflow_y_scroll()
                        .children(files.iter().map(|entry| {
                            let icon = if entry.is_directory {
                                IconName::Folder
                            } else {
                                IconName::FileRust
                            };
                            h_flex()
                                .gap_1()
                                .child(Icon::new(icon).size(IconSize::Small).color(Color::Muted))
                                .child(
                                    Label::new(entry.name.clone())
                                        .size(LabelSize::Small)
                                        .color(Color::Muted),
                                )
                        })),
                )
            })
    }

    fn render_target(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let is_local = self.client.project().read(cx).is_local();
        h_flex()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .child(render_input(&self.target_editor, true, cx)),
            )
            .when(is_local, |this| {
                this.child(
                    IconButton::new("move-files-browse", IconName::Folder)
                        .tooltip(Tooltip::text("Select Target Directory"))
                        .disabled(self.browse_task.is_some())
                        .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
                )
            })
    }

    fn render_editing(&self, cx: &mut Context<Self>) -> Section {
        Section::new().child(
            v_flex()
                .gap_3()
                .child(self.render_summary())
                .child(labeled("To directory:", self.render_target(cx)))
                .child(
                    Checkbox::new(
                        "move-files-search-for-references",
                        ToggleState::from(self.form.search_for_references),
                    )
                    .label("Search for references")
                    .on_click(cx.listener(
                        |this, state: &ToggleState, _, cx| {
                            this.set_search_for_references(state.selected(), cx)
                        },
                    )),
                )
                .children(render_status_banner(
                    &self.validation,
                    self.apply_error.as_deref(),
                )),
        )
    }

    fn render_no_owning_module(&self) -> Section {
        Section::new().child(
            h_flex()
                .gap_2()
                .child(
                    Icon::new(IconName::Warning)
                        .size(IconSize::Small)
                        .color(Color::Warning),
                )
                .child(Label::new(NO_OWNING_MODULE_PROMPT)),
        )
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> ModalFooter {
        let (cancel_id, confirm_id, confirm_label, confirm_disabled) = match self.stage {
            Stage::Editing => (
                "move-files-cancel",
                "move-files-refactor",
                "Refactor",
                !self.validation.can_submit(),
            ),
            Stage::ConfirmNoOwningModule => (
                "move-files-no-module-cancel",
                "move-files-no-module-continue",
                "Continue",
                false,
            ),
            Stage::Conflicts(_) => (
                "move-files-conflicts-cancel",
                "move-files-conflicts-continue",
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

impl EventEmitter<DismissEvent> for MoveFilesModal {}
impl ModalView for MoveFilesModal {}

impl Focusable for MoveFilesModal {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.stage {
            Stage::Editing => self.target_editor.focus_handle(cx),
            Stage::ConfirmNoOwningModule | Stage::Conflicts(_) => self.focus_handle.clone(),
        }
    }
}

impl Render for MoveFilesModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.stage != Stage::Editing && !self.focus_handle.contains_focused(window, cx) {
            window.focus(&self.focus_handle, cx);
        }
        let (headline, section) = match &self.stage {
            Stage::Editing => ("Move", self.render_editing(cx)),
            Stage::ConfirmNoOwningModule => ("Move", self.render_no_owning_module()),
            Stage::Conflicts(conflicts) => (
                "Problems Detected",
                Section::new().child(render_conflict_list("move-files-conflicts", conflicts)),
            ),
        };
        v_flex()
            .key_context("MoveFilesModal")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::cancel_editor))
            .elevation_3(cx)
            .w(rems(36.))
            .child(
                Modal::new("move-files", None)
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

    fn entry(name: &str, is_directory: bool) -> MoveFileEntry {
        MoveFileEntry {
            uri: format!("file:///project/src/{name}"),
            name: name.into(),
            is_directory,
        }
    }

    fn data() -> MoveFilesData {
        MoveFilesData {
            files: vec![entry("foo.rs", false)],
            initial_target_dir: "/project/src/inner".into(),
            has_owning_module: true,
        }
    }

    #[test]
    fn move_files_summary() {
        assert_eq!(summary(&[entry("foo.rs", false)]), "Move file foo.rs");
        assert_eq!(summary(&[entry("foo", true)]), "Move directory foo");
        assert_eq!(
            summary(&[entry("a.rs", false), entry("b.rs", false)]),
            "Move 2 files"
        );
        assert_eq!(
            summary(&[entry("a", true), entry("b", true)]),
            "Move 2 directories"
        );
        assert_eq!(
            summary(&[entry("a.rs", false), entry("b", true), entry("c.rs", false)]),
            "Move 3 items"
        );
    }

    #[test]
    fn move_files_target_dir_selection() {
        let path = "/project/src/inner";
        assert_eq!(&path[last_component_selection(path).unwrap()], "inner");
        assert_eq!(last_component_selection("C:\\src\\inner"), Some(7..12));
        assert_eq!(last_component_selection("/src/"), None);
        assert_eq!(last_component_selection("/src"), None);
        assert_eq!(last_component_selection("src"), None);
        assert_eq!(last_component_selection(""), None);
    }

    #[test]
    fn move_files_target_validation() {
        let mut form = MoveFilesForm::new(&data(), true);
        assert!(form.has_target());
        form.target_dir = "  ".into();
        assert!(!form.has_target());

        let mut validation = ValidationState::pending();
        assert!(!validation.can_submit());
        validation.update(Ok(RefactoringValidateResult {
            valid: false,
            error: Some("Please choose target directory different from current".into()),
            signature_preview: None,
            warning: None,
        }));
        assert!(!validation.can_submit());
        assert_eq!(
            validation.error.as_deref(),
            Some("Please choose target directory different from current")
        );
    }

    #[test]
    fn move_files_no_owning_module_confirmation() {
        let mut form = MoveFilesForm::new(&data(), true);
        let mut validation = ValidationState::pending();
        validation.update(Ok(RefactoringValidateResult {
            valid: true,
            error: None,
            signature_preview: None,
            warning: Some("Target directory is not owned by any module".into()),
        }));
        assert!(validation.can_submit());
        assert_eq!(form.confirmation(&validation), Confirmation::NoOwningModule);

        form.search_for_references = false;
        assert_eq!(form.confirmation(&validation), Confirmation::None);

        form.search_for_references = true;
        validation.invalidate();
        validation.update(Ok(RefactoringValidateResult {
            valid: true,
            error: None,
            signature_preview: None,
            warning: None,
        }));
        assert_eq!(form.confirmation(&validation), Confirmation::None);
    }

    #[test]
    fn move_files_payloads() {
        let mut form = MoveFilesForm::new(&data(), false);
        form.target_dir = " /project/src/other ".into();
        let apply = serde_json::to_value(form.apply_params("s-3", false)).unwrap();
        assert_eq!(
            apply,
            json!({
                "sessionId": "s-3",
                "input": {
                    "kind": "moveFiles",
                    "targetDir": "/project/src/other",
                    "searchForReferences": false,
                },
                "forceIgnoreConflicts": false,
            })
        );
        assert_eq!(
            serde_json::to_value(form.validate_params("s-3")).unwrap(),
            json!({ "sessionId": "s-3", "input": apply["input"] })
        );
    }

    #[test]
    fn move_files_parses_prepared_data() {
        let data: MoveFilesData = serde_json::from_value(json!({
            "files": [
                { "uri": "file:///p/src/a.rs", "name": "a.rs", "isDirectory": false },
                { "uri": "file:///p/src/b", "name": "b", "isDirectory": true },
            ],
            "initialTargetDir": "/p/src",
            "hasOwningModule": false,
        }))
        .unwrap();
        let form = MoveFilesForm::new(&data, true);
        assert_eq!(form.target_dir, "/p/src");
        assert_eq!(summary(&form.files), "Move 2 items");
    }
}
