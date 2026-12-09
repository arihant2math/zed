//! Modals for creating a new Rust project and adding user templates.
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/newProject/ui/RsNewProjectPanel.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/newProject/ui/AddUserTemplateDialog.kt

use std::{fmt, future::Future, path::PathBuf};

use anyhow::Result;
use db::kvp::KeyValueStore;
use editor::{Editor, EditorEvent};
use gpui::{
    App, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, PathPromptOptions,
    Subscription, Task, WeakEntity, Window,
};
use project::DirectoryLister;
use serde::{Deserialize, Serialize};
use ui::{
    Banner, ListItem, ListItemSpacing, Modal, ModalFooter, ModalHeader, Section, Tooltip,
    prelude::*,
};
use util::ResultExt as _;
use workspace::{
    ModalView, OpenOptions, OpenPathPromptMode, OpenVisible, Toast, Workspace,
    notifications::NotificationId,
};

use crate::{
    RoverClient,
    actions::{AddUserTemplate, NewRustProject},
    new_crate_modal::{
        VALIDATION_DEBOUNCE, Validated, ValidationStatus, render_field, render_input,
        show_server_missing_toast, single_line_editor,
    },
    protocol::{
        EmptyParams, InstallCargoGenerate, InstallCargoGenerateParams, NewProjectCreate,
        NewProjectParams, NewProjectTemplates, NewProjectTemplatesResult, NewProjectValidate,
        NewProjectValidateResult, ProjectTemplate, ProjectTemplateKind,
    },
};

/// The `db::kvp` key holding the user's project templates as a JSON array.
pub const USER_TEMPLATES_KEY: &str = "rover.user_project_templates";

/// The `rover/newProject/*` template id of templates given by their repository URL.
pub const CUSTOM_TEMPLATE_ID: &str = "custom";

const KNOWN_URL_PREFIXES: [&str; 2] = ["http://", "https://"];

pub fn init(cx: &mut App) {
    cx.observe_new(|workspace: &mut Workspace, _, _| {
        workspace
            .register_action(|workspace, _: &NewRustProject, window, cx| {
                show_new_project_modal(workspace, window, cx);
            })
            .register_action(|workspace, _: &AddUserTemplate, window, cx| {
                let store = UserTemplateStore::global(cx);
                let existing = store.load();
                workspace.toggle_modal(window, cx, |window, cx| {
                    AddUserTemplateModal::new(store, existing, window, cx)
                });
            });
    })
    .detach();
}

/// Fetches the project templates and opens the New Rust Project modal.
pub fn show_new_project_modal(
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let Some(client) = RoverClient::for_workspace(workspace, cx) else {
        show_server_missing_toast::<NewRustProjectModal>(workspace, cx);
        return;
    };
    let location = default_location(workspace, cx);
    let store = UserTemplateStore::global(cx);
    let request = client.request::<NewProjectTemplates>(EmptyParams {}, cx);
    cx.spawn_in(window, async move |workspace, cx| {
        let templates = request.await;
        workspace.update_in(cx, |workspace, window, cx| {
            let templates = match templates {
                Ok(templates) => templates,
                Err(error) => {
                    workspace.show_toast(
                        Toast::new(
                            NotificationId::unique::<NewRustProjectModal>(),
                            format!("Failed to load project templates: {error:#}"),
                        ),
                        cx,
                    );
                    return;
                }
            };
            let draft = NewProjectDraft::new(location, templates, store.load());
            let handle = cx.entity().downgrade();
            workspace.toggle_modal(window, cx, |window, cx| {
                NewRustProjectModal::new(handle, client, store, draft, window, cx)
            });
        })
    })
    .detach_and_log_err(cx);
}

/// The directory next to the first project folder, or the home directory.
fn default_location(workspace: &Workspace, cx: &App) -> String {
    workspace
        .project()
        .read(cx)
        .visible_worktrees(cx)
        .next()
        .and_then(|worktree| worktree.read(cx).abs_path().parent().map(PathBuf::from))
        .unwrap_or_else(|| util::paths::home_dir().clone())
        .display()
        .to_string()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserTemplate {
    pub name: String,
    pub url: String,
}

/// The user templates persisted in `db::kvp`.
#[derive(Clone)]
pub struct UserTemplateStore(KeyValueStore);

impl UserTemplateStore {
    pub fn new(store: KeyValueStore) -> Self {
        Self(store)
    }

    pub fn global(cx: &App) -> Self {
        Self::new(KeyValueStore::global(cx))
    }

    pub fn load(&self) -> Vec<UserTemplate> {
        self.0
            .read_kvp(USER_TEMPLATES_KEY)
            .log_err()
            .flatten()
            .and_then(|json| serde_json::from_str(&json).log_err())
            .unwrap_or_default()
    }

    pub fn save(
        &self,
        templates: &[UserTemplate],
    ) -> impl Future<Output = Result<()>> + Send + use<> {
        let json = serde_json::to_string(templates);
        let store = self.0.clone();
        async move { store.write_kvp(USER_TEMPLATES_KEY.to_string(), json?).await }
    }
}

/// The template name suggested for a repository URL, the last path segment without `.git`.
pub fn suggest_template_name(url: &str) -> Option<String> {
    let url = url.trim();
    if !KNOWN_URL_PREFIXES
        .iter()
        .any(|prefix| url.starts_with(prefix))
    {
        return None;
    }
    let url = url.strip_suffix('/').unwrap_or(url);
    let url = url.strip_suffix(".git").unwrap_or(url);
    let name = url.rsplit('/').next().unwrap_or(url);
    Some(name.to_string())
}

/// The name to fill in after the URL field changed from `previous_url` to `url`. A name is only
/// suggested when the whole URL was inserted at once and no name has been entered yet.
pub fn suggested_name_on_url_edit(previous_url: &str, url: &str, name: &str) -> Option<String> {
    if !previous_url.is_empty() || url.is_empty() || !name.trim().is_empty() {
        return None;
    }
    suggest_template_name(url)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddTemplateError {
    BlankUrl,
    BlankName,
    DuplicateName(String),
}

impl fmt::Display for AddTemplateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BlankUrl => write!(f, "Template URL can't be empty"),
            Self::BlankName => write!(f, "Template name can't be empty"),
            Self::DuplicateName(name) => write!(f, "Template `{name}` already exists"),
        }
    }
}

/// Checks a template entered by the user against the existing user templates.
pub fn validate_user_template(
    name: &str,
    url: &str,
    existing: &[UserTemplate],
) -> Result<UserTemplate, AddTemplateError> {
    let name = name.trim();
    let url = url.trim();
    if url.is_empty() {
        return Err(AddTemplateError::BlankUrl);
    }
    if name.is_empty() {
        return Err(AddTemplateError::BlankName);
    }
    if existing.iter().any(|template| template.name == name) {
        return Err(AddTemplateError::DuplicateName(name.to_string()));
    }
    Ok(UserTemplate {
        name: name.to_string(),
        url: url.to_string(),
    })
}

/// The part of a template URL shown next to its name.
pub fn short_link(url: &str) -> &str {
    url.split_once("//").map_or(url, |(_, rest)| rest)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplateEntry<'a> {
    Default(&'a ProjectTemplate),
    User(&'a UserTemplate),
}

impl<'a> TemplateEntry<'a> {
    pub fn name(self) -> &'a str {
        match self {
            Self::Default(template) => &template.name,
            Self::User(template) => &template.name,
        }
    }

    pub fn url(self) -> Option<&'a str> {
        match self {
            Self::Default(template) => template.url.as_deref(),
            Self::User(template) => Some(&template.url),
        }
    }

    /// Whether the template is instantiated with `cargo-generate`.
    pub fn is_custom(self) -> bool {
        match self {
            Self::Default(template) => template.kind == ProjectTemplateKind::Custom,
            Self::User(_) => true,
        }
    }

    pub fn is_removable(self) -> bool {
        matches!(self, Self::User(_))
    }

    pub fn template_id(self) -> &'a str {
        match self {
            Self::Default(template) => &template.id,
            Self::User(_) => CUSTOM_TEMPLATE_ID,
        }
    }

    pub fn custom_url(self) -> Option<&'a str> {
        match self {
            Self::Default(_) => None,
            Self::User(template) => Some(&template.url),
        }
    }
}

/// The built-in templates followed by the user's templates, with one of them selected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateList {
    defaults: Vec<ProjectTemplate>,
    user: Vec<UserTemplate>,
    selected: usize,
}

impl TemplateList {
    pub fn new(defaults: Vec<ProjectTemplate>, user: Vec<UserTemplate>) -> Self {
        Self {
            defaults,
            user,
            selected: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.defaults.len() + self.user.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn entry(&self, ix: usize) -> Option<TemplateEntry<'_>> {
        match self.defaults.get(ix) {
            Some(template) => Some(TemplateEntry::Default(template)),
            None => self
                .user
                .get(ix - self.defaults.len())
                .map(TemplateEntry::User),
        }
    }

    pub fn entries(&self) -> impl Iterator<Item = TemplateEntry<'_>> {
        self.defaults
            .iter()
            .map(TemplateEntry::Default)
            .chain(self.user.iter().map(TemplateEntry::User))
    }

    pub fn selected_index(&self) -> usize {
        self.selected
    }

    pub fn selected(&self) -> Option<TemplateEntry<'_>> {
        self.entry(self.selected)
    }

    pub fn select(&mut self, ix: usize) -> bool {
        if ix >= self.len() || ix == self.selected {
            return false;
        }
        self.selected = ix;
        true
    }

    pub fn user_templates(&self) -> &[UserTemplate] {
        &self.user
    }

    /// Replaces the user templates, keeping the selected position where possible.
    pub fn set_user_templates(&mut self, user: Vec<UserTemplate>) {
        self.user = user;
        self.selected = self.selected.min(self.len().saturating_sub(1));
    }

    pub fn can_remove_selected(&self) -> bool {
        self.selected().is_some_and(TemplateEntry::is_removable)
    }

    /// The user templates left after removing the selected one, if it is a user template.
    pub fn without_selected(&self) -> Option<Vec<UserTemplate>> {
        let TemplateEntry::User(selected) = self.selected()? else {
            return None;
        };
        Some(
            self.user
                .iter()
                .filter(|template| template.name != selected.name)
                .cloned()
                .collect(),
        )
    }
}

/// Builds the `rover/newProject/*` parameters from the form fields.
pub fn project_params(
    location: &str,
    project_name: &str,
    toolchain: &str,
    template: TemplateEntry<'_>,
) -> NewProjectParams {
    let toolchain = toolchain.trim();
    NewProjectParams {
        parent_dir: location.trim().to_string(),
        project_name: project_name.trim().to_string(),
        template_id: template.template_id().to_string(),
        custom_url: template.custom_url().map(str::to_string),
        toolchain_path: (!toolchain.is_empty()).then(|| toolchain.to_string()),
    }
}

/// The non-editor state of the New Rust Project form.
#[derive(Clone, Debug)]
pub struct ProjectForm {
    pub templates: TemplateList,
    pub validation: Option<Validated<NewProjectParams>>,
    pub cargo_generate_installed: bool,
}

impl ProjectForm {
    pub fn new(templates: TemplateList, cargo_generate_installed: bool) -> Self {
        Self {
            templates,
            validation: None,
            cargo_generate_installed,
        }
    }

    /// Records the parameters for the current field values, returning whether they changed.
    pub fn set_params(&mut self, params: Option<NewProjectParams>) -> bool {
        match (&mut self.validation, params) {
            (Some(validation), Some(params)) => validation.set_input(params),
            (None, None) => false,
            (validation, params) => {
                *validation = params.map(Validated::new);
                true
            }
        }
    }

    pub fn needs_request(&self) -> bool {
        self.validation.as_ref().is_some_and(|validation| {
            !validation.input().project_name.is_empty()
                && *validation.status() == ValidationStatus::Pending
        })
    }

    /// Whether the selected template needs `cargo-generate`, which is not installed.
    pub fn needs_cargo_generate(&self) -> bool {
        !self.cargo_generate_installed
            && self
                .templates
                .selected()
                .is_some_and(TemplateEntry::is_custom)
    }

    pub fn resolve(&mut self, params: &NewProjectParams, result: Result<NewProjectValidateResult>) {
        let Some(validation) = &mut self.validation else {
            return;
        };
        let status = match result {
            Ok(result) if result.valid => ValidationStatus::Valid,
            Ok(result) => {
                if result.need_install_cargo_generate && validation.input() == params {
                    self.cargo_generate_installed = false;
                }
                ValidationStatus::Invalid(
                    result
                        .error
                        .unwrap_or_else(|| "Invalid project settings".to_string()),
                )
            }
            Err(error) => ValidationStatus::Invalid(format!("{error:#}")),
        };
        validation.resolve(params, status);
    }

    pub fn cargo_generate_installed(&mut self) {
        self.cargo_generate_installed = true;
        if let Some(validation) = &mut self.validation {
            validation.invalidate();
        }
    }

    pub fn error(&self) -> Option<&str> {
        self.validation.as_ref()?.error()
    }

    pub fn can_create(&self) -> bool {
        !self.needs_cargo_generate()
            && self.validation.as_ref().is_some_and(|validation| {
                !validation.input().project_name.is_empty() && validation.is_valid()
            })
    }
}

/// Everything needed to (re)build the New Rust Project modal.
#[derive(Clone, Debug)]
struct NewProjectDraft {
    location: String,
    project_name: String,
    toolchain: String,
    templates: TemplateList,
    cargo_generate_installed: bool,
}

impl NewProjectDraft {
    fn new(location: String, result: NewProjectTemplatesResult, user: Vec<UserTemplate>) -> Self {
        Self {
            location,
            project_name: String::new(),
            toolchain: result.detected_toolchain.unwrap_or_default(),
            templates: TemplateList::new(result.templates, user),
            cargo_generate_installed: result.cargo_generate_installed,
        }
    }
}

pub struct NewRustProjectModal {
    workspace: WeakEntity<Workspace>,
    client: RoverClient,
    store: UserTemplateStore,
    location_editor: Entity<Editor>,
    name_editor: Entity<Editor>,
    toolchain_editor: Entity<Editor>,
    form: ProjectForm,
    add_template: Option<(Entity<AddUserTemplateModal>, [Subscription; 2])>,
    validation_task: Option<Task<()>>,
    install_task: Option<Task<()>>,
    create_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl NewRustProjectModal {
    fn new(
        workspace: WeakEntity<Workspace>,
        client: RoverClient,
        store: UserTemplateStore,
        draft: NewProjectDraft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let location_editor = single_line_editor("Location", &draft.location, window, cx);
        let name_editor = single_line_editor("Project name", &draft.project_name, window, cx);
        let toolchain_editor =
            single_line_editor("Toolchain location", &draft.toolchain, window, cx);
        let subscriptions = [&location_editor, &name_editor, &toolchain_editor]
            .into_iter()
            .map(|editor| {
                cx.subscribe_in(editor, window, |this, _, event, window, cx| {
                    if let EditorEvent::BufferEdited = event {
                        this.fields_changed(window, cx);
                    }
                })
            })
            .collect();
        let mut this = Self {
            workspace,
            client,
            store,
            location_editor,
            name_editor,
            toolchain_editor,
            form: ProjectForm::new(draft.templates, draft.cargo_generate_installed),
            add_template: None,
            validation_task: None,
            install_task: None,
            create_task: None,
            _subscriptions: subscriptions,
        };
        this.fields_changed(window, cx);
        this
    }

    pub fn form(&self) -> &ProjectForm {
        &self.form
    }

    fn draft(&self, cx: &App) -> NewProjectDraft {
        NewProjectDraft {
            location: self.location_editor.read(cx).text(cx),
            project_name: self.name_editor.read(cx).text(cx),
            toolchain: self.toolchain_editor.read(cx).text(cx),
            templates: self.form.templates.clone(),
            cargo_generate_installed: self.form.cargo_generate_installed,
        }
    }

    fn params(&self, cx: &App) -> Option<NewProjectParams> {
        let template = self.form.templates.selected()?;
        Some(project_params(
            &self.location_editor.read(cx).text(cx),
            &self.name_editor.read(cx).text(cx),
            &self.toolchain_editor.read(cx).text(cx),
            template,
        ))
    }

    fn fields_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.form.set_params(self.params(cx)) {
            self.schedule_validation(window, cx);
        }
        cx.notify();
    }

    fn schedule_validation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let params = self
            .form
            .validation
            .as_ref()
            .map(|validation| validation.input().clone());
        let Some(params) = params.filter(|_| self.form.needs_request()) else {
            self.validation_task = None;
            return;
        };
        self.validation_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(VALIDATION_DEBOUNCE).await;
            let Ok(request) = this.update(cx, |this, cx| {
                this.client
                    .request::<NewProjectValidate>(params.clone(), cx)
            }) else {
                return;
            };
            let result = request.await;
            this.update(cx, |this, cx| {
                this.form.resolve(&params, result);
                this.validation_task = None;
                cx.notify();
            })
            .ok();
        }));
    }

    fn select_template(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.form.templates.select(ix) {
            self.fields_changed(window, cx);
        }
    }

    fn set_user_templates(
        &mut self,
        templates: Vec<UserTemplate>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.form.templates.set_user_templates(templates);
        self.fields_changed(window, cx);
    }

    fn add_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let existing = self.form.templates.user_templates().to_vec();
        let store = self.store.clone();
        let modal = cx.new(|cx| AddUserTemplateModal::new(store, existing, window, cx));
        let added = cx.subscribe_in(
            &modal,
            window,
            |this, _, UserTemplatesChanged(templates), window, cx| {
                this.set_user_templates(templates.clone(), window, cx);
            },
        );
        let dismissed = cx.subscribe_in(&modal, window, |this, _, _: &DismissEvent, window, cx| {
            this.add_template = None;
            window.focus(&this.name_editor.focus_handle(cx), cx);
            cx.notify();
        });
        window.focus(&modal.focus_handle(cx), cx);
        self.add_template = Some((modal, [added, dismissed]));
        cx.notify();
    }

    fn remove_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(remaining) = self.form.templates.without_selected() else {
            return;
        };
        let save = self.store.save(&remaining);
        db::write_and_log(cx, move || save);
        self.set_user_templates(remaining, window, cx);
    }

    fn browse_location(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspace.upgrade() else {
            return;
        };
        let draft = self.draft(cx);
        let client = self.client.clone();
        let store = self.store.clone();
        let options = PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Select Location".into()),
        };
        let paths = workspace.update(cx, |workspace, cx| {
            let lister = DirectoryLister::Project(workspace.project().clone());
            workspace.prompt_for_open_path(
                options,
                lister,
                OpenPathPromptMode::SelectPath,
                window,
                cx,
            )
        });
        let this = cx.entity().downgrade();
        let workspace = self.workspace.clone();
        window
            .spawn(cx, async move |cx| {
                let path = paths
                    .await
                    .ok()
                    .flatten()
                    .and_then(|result| result.paths.into_iter().next());
                cx.update(|window, cx| {
                    let location = path.map(|path| path.display().to_string());
                    if let Some(this) = this.upgrade() {
                        if let Some(location) = location {
                            this.update(cx, |this, cx| {
                                this.location_editor
                                    .update(cx, |editor, cx| editor.set_text(location, window, cx));
                            });
                        }
                        return;
                    }
                    // The in-app path prompt replaces the active modal, so reopen it afterwards.
                    let mut draft = draft;
                    if let Some(location) = location {
                        draft.location = location;
                    }
                    workspace
                        .update(cx, |workspace, cx| {
                            let handle = cx.entity().downgrade();
                            workspace.toggle_modal(window, cx, |window, cx| {
                                NewRustProjectModal::new(handle, client, store, draft, window, cx)
                            });
                        })
                        .ok();
                })
            })
            .detach_and_log_err(cx);
    }

    fn install_cargo_generate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.install_task.is_some() {
            return;
        }
        let toolchain = self.toolchain_editor.read(cx).text(cx);
        let toolchain = toolchain.trim();
        let params = InstallCargoGenerateParams {
            toolchain_path: (!toolchain.is_empty()).then(|| toolchain.to_string()),
        };
        let request = self.client.request::<InstallCargoGenerate>(params, cx);
        self.install_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            this.update_in(cx, |this, window, cx| {
                this.install_task = None;
                match result {
                    Ok(result) if result.success => this.form.cargo_generate_installed(),
                    Ok(result) => this.show_install_error(result.stderr, cx),
                    Err(error) => this.show_install_error(Some(format!("{error:#}")), cx),
                }
                this.schedule_validation(window, cx);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn show_install_error(&self, details: Option<String>, cx: &mut App) {
        let mut message = "Failed to install cargo-generate".to_string();
        if let Some(details) = details.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
            message.push_str(": ");
            message.push_str(details);
        }
        self.workspace
            .update(cx, |workspace, cx| {
                workspace.show_toast(Toast::new(NotificationId::unique::<Self>(), message), cx);
            })
            .ok();
    }

    fn confirm(&mut self, _: &menu::Confirm, window: &mut Window, cx: &mut Context<Self>) {
        if !self.form.can_create() || self.create_task.is_some() {
            return;
        }
        let Some(params) = self
            .form
            .validation
            .as_ref()
            .map(|validation| validation.input().clone())
        else {
            return;
        };
        let request = self.client.request::<NewProjectCreate>(params.clone(), cx);
        self.create_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            this.update_in(cx, |this, window, cx| {
                this.create_task = None;
                match result {
                    Ok(result) => {
                        this.project_created(PathBuf::from(result.created_path), window, cx)
                    }
                    Err(error) => {
                        if let Some(validation) = &mut this.form.validation {
                            validation
                                .resolve(&params, ValidationStatus::Invalid(format!("{error:#}")));
                        }
                        cx.notify();
                    }
                }
            })
            .ok();
        }));
        cx.notify();
    }

    fn project_created(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.workspace
            .update(cx, |workspace, cx| {
                let options = OpenOptions {
                    visible: Some(OpenVisible::All),
                    ..OpenOptions::default()
                };
                let open = workspace.open_paths(vec![path], options, None, window, cx);
                cx.spawn(async move |_, _| {
                    for result in open.await.into_iter().flatten() {
                        result.log_err();
                    }
                })
                .detach();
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

    fn render_templates(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self.form.templates.selected_index();
        let rows =
            self.form
                .templates
                .entries()
                .enumerate()
                .map(|(ix, template)| {
                    let icon = if template.is_custom() {
                        IconName::Download
                    } else {
                        IconName::FileRust
                    };
                    let link = template
                        .is_custom()
                        .then(|| template.url())
                        .flatten()
                        .map(|url| short_link(url).to_string());
                    ListItem::new(("template", ix))
                        .spacing(ListItemSpacing::Sparse)
                        .toggle_state(ix == selected)
                        .start_slot(Icon::new(icon).color(Color::Muted))
                        .child(
                            h_flex()
                                .gap_1()
                                .child(Label::new(template.name().to_string()))
                                .when_some(link, |this, link| {
                                    this.child(
                                        Label::new(link)
                                            .size(LabelSize::Small)
                                            .color(Color::Muted)
                                            .truncate(),
                                    )
                                }),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select_template(ix, window, cx)
                        }))
                })
                .collect::<Vec<_>>();
        let can_remove = self.form.templates.can_remove_selected();
        v_flex()
            .w_full()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().colors().border)
            .child(
                v_flex()
                    .id("project-templates")
                    .max_h(rems(12.))
                    .overflow_y_scroll()
                    .p_1()
                    .children(rows),
            )
            .child(
                h_flex()
                    .p_1()
                    .gap_1()
                    .border_t_1()
                    .border_color(cx.theme().colors().border_variant)
                    .child(
                        IconButton::new("add-template", IconName::Plus)
                            .icon_size(IconSize::Small)
                            .tooltip(Tooltip::text("Add Template"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.add_template(window, cx)),
                            ),
                    )
                    .child(
                        IconButton::new("remove-template", IconName::Dash)
                            .icon_size(IconSize::Small)
                            .tooltip(Tooltip::text("Remove Template"))
                            .disabled(!can_remove)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.remove_template(window, cx)),
                            ),
                    ),
            )
    }
}

impl EventEmitter<DismissEvent> for NewRustProjectModal {}
impl ModalView for NewRustProjectModal {}

impl Focusable for NewRustProjectModal {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.add_template {
            Some((modal, _)) => modal.focus_handle(cx),
            None => self.name_editor.focus_handle(cx),
        }
    }
}

impl Render for NewRustProjectModal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((modal, _)) = &self.add_template {
            return v_flex()
                .key_context("NewRustProjectModal")
                .child(modal.clone())
                .into_any_element();
        }

        let creating = self.create_task.is_some();
        let installing = self.install_task.is_some();
        let error = self
            .form
            .error()
            .filter(|_| !self.form.needs_cargo_generate())
            .map(str::to_string);
        let cargo_generate_banner = self.form.needs_cargo_generate().then(|| {
            Banner::new()
                .severity(Severity::Warning)
                .child(Label::new(
                    "cargo-generate is needed to create a project from a custom template",
                ))
                .action_slot(
                    Button::new(
                        "install-cargo-generate",
                        "Install cargo-generate using cargo",
                    )
                    .loading(installing)
                    .disabled(installing)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.install_cargo_generate(window, cx)),
                    ),
                )
        });
        let footer = h_flex()
            .gap_1()
            .child(Button::new("cancel", "Cancel").on_click(
                cx.listener(|this, _, window, cx| this.cancel(&menu::Cancel, window, cx)),
            ))
            .child(
                Button::new("create", "Create")
                    .style(ButtonStyle::Filled)
                    .loading(creating)
                    .disabled(!self.form.can_create() || creating)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.confirm(&menu::Confirm, window, cx)),
                    ),
            );

        v_flex()
            .key_context("NewRustProjectModal")
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::cancel_editor))
            .on_action(cx.listener(Self::confirm))
            .elevation_3(cx)
            .w(rems(40.))
            .child(
                Modal::new("new-rust-project", None)
                    .header(ModalHeader::new().headline("New Rust Project"))
                    .section(
                        Section::new().child(
                            v_flex()
                                .gap_3()
                                .child(render_field(
                                    "Location",
                                    h_flex()
                                        .gap_1()
                                        .child(render_input(&self.location_editor, cx))
                                        .child(
                                            IconButton::new(
                                                "browse-location",
                                                IconName::FolderOpen,
                                            )
                                            .tooltip(Tooltip::text("Browse"))
                                            .on_click(
                                                cx.listener(|this, _, window, cx| {
                                                    this.browse_location(window, cx)
                                                }),
                                            ),
                                        ),
                                ))
                                .child(render_field(
                                    "Project name",
                                    render_input(&self.name_editor, cx),
                                ))
                                .child(render_field(
                                    "Toolchain location",
                                    render_input(&self.toolchain_editor, cx),
                                ))
                                .child(render_field("Project template", self.render_templates(cx)))
                                .children(cargo_generate_banner)
                                .when_some(error, |this, error| {
                                    this.child(
                                        Label::new(error)
                                            .size(LabelSize::Small)
                                            .color(Color::Error),
                                    )
                                }),
                        ),
                    )
                    .footer(ModalFooter::new().end_slot(footer)),
            )
            .into_any_element()
    }
}

/// Emitted with the full list of user templates after one was added.
pub struct UserTemplatesChanged(pub Vec<UserTemplate>);

pub struct AddUserTemplateModal {
    store: UserTemplateStore,
    existing: Vec<UserTemplate>,
    url_editor: Entity<Editor>,
    name_editor: Entity<Editor>,
    previous_url: String,
    error: Option<AddTemplateError>,
    save_task: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl AddUserTemplateModal {
    pub fn new(
        store: UserTemplateStore,
        existing: Vec<UserTemplate>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let url_editor = single_line_editor("https://github.com/user/template", "", window, cx);
        let name_editor = single_line_editor("Template name", "", window, cx);
        let url_subscription =
            cx.subscribe_in(&url_editor, window, |this, _, event, window, cx| {
                if let EditorEvent::BufferEdited = event {
                    this.url_changed(window, cx);
                }
            });
        let name_subscription = cx.subscribe(&name_editor, |this, _, event, cx| {
            if let EditorEvent::BufferEdited = event {
                this.error = None;
                cx.notify();
            }
        });
        Self {
            store,
            existing,
            url_editor,
            name_editor,
            previous_url: String::new(),
            error: None,
            save_task: None,
            _subscriptions: [url_subscription, name_subscription],
        }
    }

    fn url_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.url_editor.read(cx).text(cx);
        let name = self.name_editor.read(cx).text(cx);
        if let Some(suggested) = suggested_name_on_url_edit(&self.previous_url, &url, &name) {
            self.name_editor
                .update(cx, |editor, cx| editor.set_text(suggested, window, cx));
        }
        self.previous_url = url;
        self.error = None;
        cx.notify();
    }

    fn confirm(&mut self, _: &menu::Confirm, window: &mut Window, cx: &mut Context<Self>) {
        if self.save_task.is_some() {
            return;
        }
        let template = match validate_user_template(
            &self.name_editor.read(cx).text(cx),
            &self.url_editor.read(cx).text(cx),
            &self.existing,
        ) {
            Ok(template) => template,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        let mut templates = self.existing.clone();
        templates.push(template);
        let save = self.store.save(&templates);
        self.save_task = Some(cx.spawn_in(window, async move |this, cx| {
            let saved = cx.background_spawn(save).await;
            this.update(cx, |this, cx| {
                this.save_task = None;
                if saved.log_err().is_some() {
                    this.existing = templates.clone();
                    cx.emit(UserTemplatesChanged(templates));
                    cx.emit(DismissEvent);
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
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

impl EventEmitter<DismissEvent> for AddUserTemplateModal {}
impl EventEmitter<UserTemplatesChanged> for AddUserTemplateModal {}
impl ModalView for AddUserTemplateModal {}

impl Focusable for AddUserTemplateModal {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.url_editor.focus_handle(cx)
    }
}

impl Render for AddUserTemplateModal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let saving = self.save_task.is_some();
        let footer = h_flex()
            .gap_1()
            .child(Button::new("cancel", "Cancel").on_click(
                cx.listener(|this, _, window, cx| this.cancel(&menu::Cancel, window, cx)),
            ))
            .child(
                Button::new("add", "Add")
                    .style(ButtonStyle::Filled)
                    .loading(saving)
                    .disabled(saving)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.confirm(&menu::Confirm, window, cx)),
                    ),
            );

        v_flex()
            .key_context("AddUserTemplateModal")
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::cancel_editor))
            .on_action(cx.listener(Self::confirm))
            .elevation_3(cx)
            .w(rems(34.))
            .child(
                Modal::new("add-user-template", None)
                    .header(ModalHeader::new().headline("Add Custom Template"))
                    .section(
                        Section::new().child(
                            v_flex()
                                .gap_3()
                                .child(render_field(
                                    "Template URL",
                                    v_flex()
                                        .gap_1()
                                        .child(render_input(&self.url_editor, cx))
                                        .child(
                                            Label::new(
                                                "Git repository URL, e.g. https://github.com/user/template",
                                            )
                                            .size(LabelSize::Small)
                                            .color(Color::Muted),
                                        ),
                                ))
                                .child(render_field("Name", render_input(&self.name_editor, cx)))
                                .when_some(self.error.as_ref(), |this, error| {
                                    this.child(
                                        Label::new(error.to_string())
                                            .size(LabelSize::Small)
                                            .color(Color::Error),
                                    )
                                }),
                        ),
                    )
                    .footer(ModalFooter::new().end_slot(footer)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use db::{
        AppDatabase,
        sqlez::thread_safe_connection::{ThreadSafeConnection, locking_queue},
    };

    fn default_templates() -> Vec<ProjectTemplate> {
        let template = |id: &str, name: &str, url: Option<&str>| ProjectTemplate {
            id: id.into(),
            name: name.into(),
            kind: if url.is_some() {
                ProjectTemplateKind::Custom
            } else {
                ProjectTemplateKind::Generic
            },
            is_default: true,
            url: url.map(Into::into),
        };
        vec![
            template("bin", "Binary (application)", None),
            template("lib", "Library", None),
            template(
                "proc-macro",
                "Procedural Macro",
                Some("https://github.com/intellij-rust/rust-procmacro-quickstart-template"),
            ),
            template(
                "wasm-pack",
                "WebAssembly Lib",
                Some("https://github.com/intellij-rust/wasm-pack-template"),
            ),
        ]
    }

    fn user(name: &str, url: &str) -> UserTemplate {
        UserTemplate {
            name: name.into(),
            url: url.into(),
        }
    }

    fn valid() -> NewProjectValidateResult {
        NewProjectValidateResult {
            valid: true,
            error: None,
            need_install_cargo_generate: false,
        }
    }

    #[test]
    fn new_project_template_name_suggestion() {
        let suggest = |url| suggest_template_name(url);
        assert_eq!(
            suggest("https://github.com/user/my-template").as_deref(),
            Some("my-template")
        );
        assert_eq!(
            suggest("http://github.com/user/my-template.git").as_deref(),
            Some("my-template")
        );
        assert_eq!(
            suggest("  https://github.com/user/my-template/  ").as_deref(),
            Some("my-template")
        );
        assert_eq!(
            suggest("https://gitlab.com/user/template.git/").as_deref(),
            Some("template")
        );
        assert_eq!(suggest("git@github.com:user/template.git"), None);
        assert_eq!(suggest("github.com/user/template"), None);
    }

    #[test]
    fn new_project_template_name_is_suggested_only_for_pasted_urls() {
        let url = "https://github.com/user/template";
        assert_eq!(
            suggested_name_on_url_edit("", url, "").as_deref(),
            Some("template")
        );
        assert_eq!(
            suggested_name_on_url_edit("", url, "  ").as_deref(),
            Some("template")
        );
        assert_eq!(suggested_name_on_url_edit("", url, "mine"), None);
        assert_eq!(
            suggested_name_on_url_edit("https://github.com/user/templat", url, ""),
            None
        );
        assert_eq!(suggested_name_on_url_edit(url, "", ""), None);
    }

    #[test]
    fn new_project_user_template_validation() {
        let existing = [user("mine", "https://github.com/user/mine")];
        assert_eq!(
            validate_user_template("  other ", " https://github.com/user/other ", &existing),
            Ok(user("other", "https://github.com/user/other"))
        );
        assert_eq!(
            validate_user_template("mine", "https://github.com/user/another", &existing),
            Err(AddTemplateError::DuplicateName("mine".into()))
        );
        assert_eq!(
            validate_user_template(" mine ", "https://github.com/user/another", &existing),
            Err(AddTemplateError::DuplicateName("mine".into()))
        );
        assert_eq!(
            validate_user_template("   ", "https://github.com/user/x", &existing),
            Err(AddTemplateError::BlankName)
        );
        assert_eq!(
            validate_user_template("x", "  ", &existing),
            Err(AddTemplateError::BlankUrl)
        );
        assert_eq!(
            AddTemplateError::DuplicateName("mine".into()).to_string(),
            "Template `mine` already exists"
        );
    }

    #[test]
    fn new_project_template_list() {
        let mut list = TemplateList::new(
            default_templates(),
            vec![
                user("a", "https://github.com/user/a"),
                user("b", "https://github.com/user/b"),
            ],
        );
        assert_eq!(list.len(), 6);
        assert_eq!(list.selected().unwrap().name(), "Binary (application)");
        assert!(!list.can_remove_selected());
        assert_eq!(list.without_selected(), None);

        assert!(list.select(2));
        let proc_macro = list.selected().unwrap();
        assert!(proc_macro.is_custom());
        assert!(!proc_macro.is_removable());
        assert_eq!(proc_macro.template_id(), "proc-macro");
        assert_eq!(proc_macro.custom_url(), None);
        assert_eq!(
            short_link(proc_macro.url().unwrap()),
            "github.com/intellij-rust/rust-procmacro-quickstart-template"
        );

        assert!(list.select(5));
        assert!(!list.select(6));
        let b = list.selected().unwrap();
        assert!(b.is_removable());
        assert_eq!(b.template_id(), CUSTOM_TEMPLATE_ID);
        assert_eq!(b.custom_url(), Some("https://github.com/user/b"));

        let remaining = list.without_selected().unwrap();
        assert_eq!(remaining, vec![user("a", "https://github.com/user/a")]);
        list.set_user_templates(remaining);
        assert_eq!(list.selected_index(), 4);
        assert_eq!(list.selected().unwrap().name(), "a");

        list.set_user_templates(Vec::new());
        assert_eq!(list.selected_index(), 3);
        assert_eq!(list.selected().unwrap().name(), "WebAssembly Lib");
        assert_eq!(short_link("no-scheme"), "no-scheme");
    }

    #[test]
    fn new_project_params_from_fields() {
        let list = TemplateList::new(
            default_templates(),
            vec![user("mine", "https://github.com/user/mine")],
        );
        let params = project_params(" /home/user ", " demo ", "  ", list.entry(0).unwrap());
        assert_eq!(
            params,
            NewProjectParams {
                parent_dir: "/home/user".into(),
                project_name: "demo".into(),
                template_id: "bin".into(),
                custom_url: None,
                toolchain_path: None,
            }
        );
        let params = project_params("/home/user", "demo", "/cargo/bin", list.entry(4).unwrap());
        assert_eq!(params.template_id, CUSTOM_TEMPLATE_ID);
        assert_eq!(
            params.custom_url.as_deref(),
            Some("https://github.com/user/mine")
        );
        assert_eq!(params.toolchain_path.as_deref(), Some("/cargo/bin"));
    }

    #[test]
    fn new_project_form_validation_state() {
        let templates = TemplateList::new(default_templates(), Vec::new());
        let mut form = ProjectForm::new(templates, true);
        let params = |name: &str, form: &ProjectForm| {
            project_params("/home/user", name, "", form.templates.selected().unwrap())
        };

        assert!(form.set_params(Some(params("", &form))));
        assert!(!form.needs_request());
        assert!(!form.can_create());

        let demo = params("demo", &form);
        assert!(form.set_params(Some(demo.clone())));
        assert!(!form.set_params(Some(demo.clone())));
        assert!(form.needs_request());
        assert!(!form.can_create());

        form.resolve(&demo, Ok(valid()));
        assert!(form.can_create());
        assert_eq!(form.error(), None);

        let other = params("other", &form);
        assert!(form.set_params(Some(other.clone())));
        form.resolve(&demo, Ok(valid()));
        assert!(!form.can_create());

        form.resolve(
            &other,
            Ok(NewProjectValidateResult {
                valid: false,
                error: Some("Directory `/home/user/other` already exists and is not empty".into()),
                need_install_cargo_generate: false,
            }),
        );
        assert!(!form.can_create());
        assert_eq!(
            form.error(),
            Some("Directory `/home/user/other` already exists and is not empty")
        );

        form.resolve(&other, Err(anyhow::anyhow!("server crashed")));
        assert_eq!(form.error(), Some("server crashed"));
    }

    #[test]
    fn new_project_form_requires_cargo_generate_for_custom_templates() {
        let templates = TemplateList::new(default_templates(), Vec::new());
        let mut form = ProjectForm::new(templates, false);
        assert!(!form.needs_cargo_generate());

        form.templates.select(3);
        assert!(form.needs_cargo_generate());
        let wasm = project_params("/home/user", "demo", "", form.templates.selected().unwrap());
        form.set_params(Some(wasm.clone()));
        form.resolve(&wasm, Ok(valid()));
        assert!(!form.can_create());

        form.cargo_generate_installed();
        assert!(!form.needs_cargo_generate());
        assert!(form.needs_request());
        form.resolve(&wasm, Ok(valid()));
        assert!(form.can_create());

        form.resolve(
            &wasm,
            Ok(NewProjectValidateResult {
                valid: false,
                error: Some(
                    "cargo-generate is needed to create a project from a custom template".into(),
                ),
                need_install_cargo_generate: true,
            }),
        );
        assert!(form.needs_cargo_generate());
        assert!(!form.can_create());
    }

    #[test]
    fn new_project_user_templates_persist() {
        let connection = futures::executor::block_on(
            ThreadSafeConnection::builder::<KeyValueStore>("new-project-user-templates", false)
                .with_write_queue_constructor(locking_queue())
                .build(),
        )
        .unwrap();
        let store = UserTemplateStore::new(KeyValueStore::from_app_db(&AppDatabase(connection)));
        assert_eq!(store.load(), Vec::new());

        let templates = vec![
            user("a", "https://github.com/user/a"),
            user("b", "https://github.com/user/b"),
        ];
        futures::executor::block_on(store.save(&templates)).unwrap();
        assert_eq!(store.load(), templates);
    }
}
