//! Modal for creating a new Cargo crate.
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/ui/CargoNewCrateDialog.kt

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::Result;
use editor::{Editor, EditorEvent};
use gpui::{
    App, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Subscription, Task,
    WeakEntity, Window,
};
use lsp::Uri;
use ui::{
    ContextMenu, DropdownMenu, DropdownStyle, IconPosition, Modal, ModalFooter, ModalHeader,
    Section, prelude::*,
};
use util::ResultExt as _;
use workspace::{ModalView, OpenOptions, Toast, Workspace, notifications::NotificationId};

use crate::{
    RoverClient,
    actions::NewCargoCrate,
    protocol::{
        CargoRefresh, CargoRefreshParams, CreateCrate, CreateCrateParams, CreateCrateResult,
    },
};

/// How long typing has to pause before the crate settings are validated.
pub const VALIDATION_DEBOUNCE: Duration = Duration::from_millis(100);

const MANIFEST_FILE: &str = "Cargo.toml";

pub fn init(cx: &mut App) {
    cx.observe_new(|workspace: &mut Workspace, _, _| {
        workspace.register_action(|workspace, _: &NewCargoCrate, window, cx| {
            if let Some(parent_directory) = default_parent_directory(workspace, cx) {
                show_new_crate_modal(workspace, parent_directory, window, cx);
            }
        });
    })
    .detach();
}

/// Opens the New Cargo Crate modal creating the crate inside `parent_directory`.
pub fn show_new_crate_modal(
    workspace: &mut Workspace,
    parent_directory: PathBuf,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let Some(client) = RoverClient::for_workspace(workspace, cx) else {
        show_server_missing_toast::<CargoNewCrateModal>(workspace, cx);
        return;
    };
    let handle = cx.entity().downgrade();
    workspace.toggle_modal(window, cx, |window, cx| {
        CargoNewCrateModal::new(handle, client, parent_directory, window, cx)
    });
}

pub(crate) fn show_server_missing_toast<T: 'static>(
    workspace: &mut Workspace,
    cx: &mut Context<Workspace>,
) {
    workspace.show_toast(
        Toast::new(
            NotificationId::unique::<T>(),
            "The Rover language server is not running",
        )
        .autohide(),
        cx,
    );
}

/// The directory of the project entry selected last, or the first worktree root.
fn default_parent_directory(workspace: &Workspace, cx: &App) -> Option<PathBuf> {
    let project = workspace.project().read(cx);
    let selected = project.active_entry().and_then(|entry_id| {
        let worktree = project.worktree_for_entry(entry_id, cx)?;
        let worktree = worktree.read(cx);
        let entry = worktree.entry_for_id(entry_id)?;
        let path = worktree.absolutize(&entry.path);
        if entry.is_dir() {
            Some(path)
        } else {
            path.parent().map(Path::to_path_buf)
        }
    });
    selected.or_else(|| {
        project
            .visible_worktrees(cx)
            .next()
            .map(|worktree| worktree.read(cx).abs_path().to_path_buf())
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CrateType {
    #[default]
    Binary,
    Library,
}

impl CrateType {
    pub const ALL: [Self; 2] = [Self::Binary, Self::Library];

    pub fn label(self) -> &'static str {
        match self {
            Self::Binary => "Binary",
            Self::Library => "Library",
        }
    }

    pub fn is_binary(self) -> bool {
        self == Self::Binary
    }
}

/// The settings the user entered for the new crate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrateSettings {
    pub crate_name: String,
    pub binary: bool,
}

impl CrateSettings {
    pub fn new(name: &str, crate_type: CrateType) -> Self {
        Self {
            crate_name: name.trim().to_string(),
            binary: crate_type.is_binary(),
        }
    }

    pub fn params(
        &self,
        parent_directory: &Path,
        validate_only: bool,
    ) -> Result<CreateCrateParams> {
        let parent_directory_uri = Uri::from_file_path(parent_directory).map_err(|()| {
            anyhow::anyhow!("invalid parent directory {}", parent_directory.display())
        })?;
        Ok(CreateCrateParams {
            parent_directory_uri,
            crate_name: self.crate_name.clone(),
            binary: self.binary,
            validate_only,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValidationStatus {
    /// Nothing is known about the input yet, or a validation request is in flight.
    Pending,
    Valid,
    Invalid(String),
}

/// The server-side validation state of some input `K`. Results for inputs that have changed
/// since the request was sent are discarded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Validated<K> {
    input: K,
    status: ValidationStatus,
}

impl<K: Clone + PartialEq> Validated<K> {
    pub fn new(input: K) -> Self {
        Self {
            input,
            status: ValidationStatus::Pending,
        }
    }

    pub fn input(&self) -> &K {
        &self.input
    }

    pub fn status(&self) -> &ValidationStatus {
        &self.status
    }

    /// Records a new input, returning whether it differs from the previous one.
    pub fn set_input(&mut self, input: K) -> bool {
        if self.input == input {
            return false;
        }
        self.input = input;
        self.status = ValidationStatus::Pending;
        true
    }

    /// Forces the current input to be validated again.
    pub fn invalidate(&mut self) {
        self.status = ValidationStatus::Pending;
    }

    /// Applies the validation result for `input`, returning whether it is still current.
    pub fn resolve(&mut self, input: &K, status: ValidationStatus) -> bool {
        if self.input != *input {
            return false;
        }
        self.status = status;
        true
    }

    pub fn is_valid(&self) -> bool {
        self.status == ValidationStatus::Valid
    }

    pub fn error(&self) -> Option<&str> {
        match &self.status {
            ValidationStatus::Invalid(error) => Some(error),
            _ => None,
        }
    }
}

impl Validated<CrateSettings> {
    pub fn needs_request(&self) -> bool {
        !self.input.crate_name.is_empty() && self.status == ValidationStatus::Pending
    }

    pub fn can_create(&self) -> bool {
        !self.input.crate_name.is_empty() && self.is_valid()
    }
}

/// The validation status reported by a `rover/createCrate` response.
pub fn create_crate_status(result: Result<CreateCrateResult>) -> ValidationStatus {
    match result {
        Ok(result) if result.valid => ValidationStatus::Valid,
        Ok(result) => ValidationStatus::Invalid(
            result
                .error
                .unwrap_or_else(|| "Invalid crate name".to_string()),
        ),
        Err(error) => ValidationStatus::Invalid(format!("{error:#}")),
    }
}

/// The manifest to open after the crate was created.
pub fn created_manifest_path(
    result: &CreateCrateResult,
    parent_directory: &Path,
    settings: &CrateSettings,
) -> PathBuf {
    result
        .created_manifest_uri
        .as_ref()
        .and_then(|uri| uri.to_file_path().ok())
        .unwrap_or_else(|| {
            parent_directory
                .join(&settings.crate_name)
                .join(MANIFEST_FILE)
        })
}

pub(crate) fn render_input(editor: &Entity<Editor>, cx: &App) -> impl IntoElement {
    div()
        .w_full()
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(cx.theme().colors().border)
        .bg(cx.theme().colors().editor_background)
        .child(editor.clone())
}

pub(crate) fn render_field(label: &'static str, field: impl IntoElement) -> impl IntoElement {
    v_flex()
        .w_full()
        .gap_1()
        .child(Label::new(label).size(LabelSize::Small).color(Color::Muted))
        .child(field)
}

pub(crate) fn single_line_editor(
    placeholder: &str,
    text: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Editor> {
    cx.new(|cx| {
        let mut editor = Editor::single_line(window, cx);
        editor.set_placeholder_text(placeholder, window, cx);
        if !text.is_empty() {
            editor.set_text(text, window, cx);
        }
        editor
    })
}

pub struct CargoNewCrateModal {
    workspace: WeakEntity<Workspace>,
    client: RoverClient,
    parent_directory: PathBuf,
    name_editor: Entity<Editor>,
    crate_type: CrateType,
    validation: Validated<CrateSettings>,
    validation_task: Option<Task<()>>,
    create_task: Option<Task<()>>,
    _name_subscription: Subscription,
}

impl CargoNewCrateModal {
    fn new(
        workspace: WeakEntity<Workspace>,
        client: RoverClient,
        parent_directory: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name_editor = single_line_editor("Crate name", "", window, cx);
        let name_subscription =
            cx.subscribe_in(&name_editor, window, |this, _, event, window, cx| {
                if let EditorEvent::BufferEdited = event {
                    this.settings_changed(window, cx);
                }
            });
        let crate_type = CrateType::default();
        Self {
            workspace,
            client,
            parent_directory,
            name_editor,
            crate_type,
            validation: Validated::new(CrateSettings::new("", crate_type)),
            validation_task: None,
            create_task: None,
            _name_subscription: name_subscription,
        }
    }

    pub fn validation(&self) -> &Validated<CrateSettings> {
        &self.validation
    }

    fn settings(&self, cx: &App) -> CrateSettings {
        CrateSettings::new(&self.name_editor.read(cx).text(cx), self.crate_type)
    }

    fn set_crate_type(
        &mut self,
        crate_type: CrateType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.crate_type = crate_type;
        self.settings_changed(window, cx);
    }

    fn settings_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.validation.set_input(self.settings(cx)) {
            self.schedule_validation(window, cx);
        }
        cx.notify();
    }

    fn schedule_validation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.validation.needs_request() {
            self.validation_task = None;
            return;
        }
        let settings = self.validation.input().clone();
        let params = settings.params(&self.parent_directory, true);
        self.validation_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(VALIDATION_DEBOUNCE).await;
            let request = this.update(cx, |this, cx| {
                params.map(|params| this.client.request::<CreateCrate>(params, cx))
            });
            let Ok(request) = request else {
                return;
            };
            let result = match request {
                Ok(request) => request.await,
                Err(error) => Err(error),
            };
            this.update(cx, |this, cx| {
                this.validation
                    .resolve(&settings, create_crate_status(result));
                this.validation_task = None;
                cx.notify();
            })
            .ok();
        }));
    }

    fn confirm(&mut self, _: &menu::Confirm, window: &mut Window, cx: &mut Context<Self>) {
        if !self.validation.can_create() || self.create_task.is_some() {
            return;
        }
        let settings = self.validation.input().clone();
        let params = match settings.params(&self.parent_directory, false) {
            Ok(params) => params,
            Err(error) => {
                self.validation
                    .resolve(&settings, ValidationStatus::Invalid(format!("{error:#}")));
                cx.notify();
                return;
            }
        };
        let request = self.client.request::<CreateCrate>(params, cx);
        self.create_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            this.update_in(cx, |this, window, cx| {
                this.create_task = None;
                match result {
                    Ok(result) if result.valid => {
                        this.crate_created(&settings, &result, window, cx)
                    }
                    result => {
                        this.validation
                            .resolve(&settings, create_crate_status(result));
                        cx.notify();
                    }
                }
            })
            .ok();
        }));
        cx.notify();
    }

    fn crate_created(
        &mut self,
        settings: &CrateSettings,
        result: &CreateCrateResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.client
            .request::<CargoRefresh>(
                CargoRefreshParams {
                    manifest_path: None,
                },
                cx,
            )
            .detach_and_log_err(cx);
        let manifest = created_manifest_path(result, &self.parent_directory, settings);
        self.workspace
            .update(cx, |workspace, cx| {
                workspace
                    .open_abs_path(manifest, OpenOptions::default(), window, cx)
                    .detach_and_log_err(cx);
            })
            .log_err();
        cx.emit(DismissEvent);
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

    fn render_type_dropdown(&self, window: &mut Window, cx: &mut Context<Self>) -> DropdownMenu {
        let this = cx.entity().downgrade();
        let current = self.crate_type;
        let menu = ContextMenu::build(window, cx, move |mut menu, _, _| {
            for crate_type in CrateType::ALL {
                let this = this.clone();
                menu = menu.toggleable_entry(
                    crate_type.label(),
                    crate_type == current,
                    IconPosition::Start,
                    None,
                    move |window, cx| {
                        this.update(cx, |this, cx| this.set_crate_type(crate_type, window, cx))
                            .ok();
                    },
                );
            }
            menu
        });
        DropdownMenu::new("crate-type", current.label(), menu)
            .style(DropdownStyle::Outlined)
            .full_width(true)
    }
}

impl EventEmitter<DismissEvent> for CargoNewCrateModal {}
impl ModalView for CargoNewCrateModal {}

impl Focusable for CargoNewCrateModal {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name_editor.focus_handle(cx)
    }
}

impl Render for CargoNewCrateModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let creating = self.create_task.is_some();
        let error = self.validation.error().map(|error| error.to_string());
        let footer = h_flex()
            .gap_1()
            .child(Button::new("cancel", "Cancel").on_click(
                cx.listener(|this, _, window, cx| this.cancel(&menu::Cancel, window, cx)),
            ))
            .child(
                Button::new("create", "Create")
                    .style(ButtonStyle::Filled)
                    .loading(creating)
                    .disabled(!self.validation.can_create() || creating)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.confirm(&menu::Confirm, window, cx)),
                    ),
            );

        v_flex()
            .key_context("CargoNewCrateModal")
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::cancel_editor))
            .on_action(cx.listener(Self::confirm))
            .elevation_3(cx)
            .w(rems(34.))
            .child(
                Modal::new("new-cargo-crate", None)
                    .header(ModalHeader::new().headline("New Cargo Crate"))
                    .section(
                        Section::new().child(
                            v_flex()
                                .gap_3()
                                .child(render_field(
                                    "Parent directory",
                                    Label::new(self.parent_directory.display().to_string())
                                        .truncate(),
                                ))
                                .child(render_field(
                                    "Name",
                                    v_flex()
                                        .gap_1()
                                        .child(render_input(&self.name_editor, cx))
                                        .when_some(error, |this, error| {
                                            this.child(
                                                Label::new(error)
                                                    .size(LabelSize::Small)
                                                    .color(Color::Error),
                                            )
                                        }),
                                ))
                                .child(render_field("Type", self.render_type_dropdown(window, cx))),
                        ),
                    )
                    .footer(ModalFooter::new().end_slot(footer)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(name: &str, crate_type: CrateType) -> CrateSettings {
        CrateSettings::new(name, crate_type)
    }

    fn parent() -> PathBuf {
        PathBuf::from(if cfg!(windows) { "C:\\work" } else { "/work" })
    }

    #[test]
    fn new_crate_settings_trim_the_name() {
        let settings = settings("  foo  ", CrateType::Library);
        assert_eq!(settings.crate_name, "foo");
        assert!(!settings.binary);
        assert!(CrateSettings::new("bar", CrateType::default()).binary);

        let params = settings.params(&parent(), true).unwrap();
        assert_eq!(params.crate_name, "foo");
        assert!(params.validate_only);
        assert_eq!(
            params.parent_directory_uri.to_file_path().unwrap(),
            parent()
        );
        assert!(settings.params(Path::new("relative"), false).is_err());
    }

    #[test]
    fn new_crate_empty_name_is_not_validated_and_cannot_be_created() {
        let validation = Validated::new(settings("   ", CrateType::Binary));
        assert!(!validation.needs_request());
        assert!(!validation.can_create());
        assert_eq!(validation.error(), None);
    }

    #[test]
    fn new_crate_validation_follows_the_latest_input() {
        let mut validation = Validated::new(settings("", CrateType::Binary));
        let foo = settings("foo", CrateType::Binary);
        assert!(validation.set_input(foo.clone()));
        assert!(!validation.set_input(foo.clone()));
        assert!(validation.needs_request());
        assert!(!validation.can_create());

        assert!(validation.resolve(&foo, ValidationStatus::Valid));
        assert!(validation.can_create());
        assert!(!validation.needs_request());

        let foo_lib = settings("foo", CrateType::Library);
        assert!(validation.set_input(foo_lib.clone()));
        assert!(!validation.can_create());
        assert!(!validation.resolve(&foo, ValidationStatus::Valid));
        assert_eq!(validation.status(), &ValidationStatus::Pending);

        let status = create_crate_status(Ok(CreateCrateResult {
            valid: false,
            error: Some("Directory foo already exists.".into()),
            created_manifest_uri: None,
        }));
        assert!(validation.resolve(&foo_lib, status));
        assert_eq!(validation.error(), Some("Directory foo already exists."));
        assert!(!validation.can_create());

        validation.invalidate();
        assert!(validation.needs_request());
    }

    #[test]
    fn new_crate_validation_reports_failures() {
        assert_eq!(
            create_crate_status(Ok(CreateCrateResult {
                valid: false,
                error: None,
                created_manifest_uri: None,
            })),
            ValidationStatus::Invalid("Invalid crate name".into())
        );
        assert_eq!(
            create_crate_status(Err(anyhow::anyhow!("server crashed"))),
            ValidationStatus::Invalid("server crashed".into())
        );
        assert_eq!(
            create_crate_status(Ok(CreateCrateResult {
                valid: true,
                error: None,
                created_manifest_uri: None,
            })),
            ValidationStatus::Valid
        );
    }

    #[test]
    fn new_crate_manifest_path() {
        let foo = settings("foo", CrateType::Binary);
        let mut result = CreateCrateResult {
            valid: true,
            error: None,
            created_manifest_uri: None,
        };
        assert_eq!(
            created_manifest_path(&result, &parent(), &foo),
            parent().join("foo").join("Cargo.toml")
        );
        let manifest = parent().join("bar").join("Cargo.toml");
        result.created_manifest_uri = Some(Uri::from_file_path(&manifest).unwrap());
        assert_eq!(created_manifest_path(&result, &parent(), &foo), manifest);
    }

    #[test]
    fn new_crate_types() {
        assert_eq!(CrateType::default(), CrateType::Binary);
        assert_eq!(CrateType::ALL.map(CrateType::label), ["Binary", "Library"]);
        assert!(!CrateType::Library.is_binary());
    }
}
