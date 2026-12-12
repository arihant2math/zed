//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/toolwindow/CargoToolWindow.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/toolwindow/CargoProjectsTree.kt
//!
//! The Cargo workspace and features panel.

mod model;
mod render;

use std::path::PathBuf;

use anyhow::{Context as _, Result, anyhow};
use db::kvp::KeyValueStore;
use editor::{Editor, EditorEvent};
use gpui::{
    Action, AsyncWindowContext, Entity, EventEmitter, FocusHandle, Focusable, PathPromptOptions,
    Point, ScrollStrategy, Subscription, Task, UniformListScrollHandle, WeakEntity,
};
use project::{
    DirectoryLister, Project, TaskSourceKind,
    lsp_store::{
        LspStoreEvent, lsp_ext_command::runnable_to_task_template, rover_ext::ROVER_SERVER_NAME,
    },
};
use serde::{Deserialize, Serialize};
use task::TaskContext;
use ui::{ContextMenu, prelude::*};
use util::{ResultExt as _, TryFutureExt as _};
use workspace::{
    OpenOptions, OpenPathPromptMode, Workspace,
    dock::{DockPosition, Panel, PanelEvent},
    notifications::DetachAndPromptErr as _,
};

use crate::{
    RoverClient,
    actions::{
        AttachCargoToml, CollapseAllCargoNodes, DetachCargoProject, DisableAllFeatures,
        EnableAllFeatures, ExpandAllCargoNodes, OpenCargoToml, OpenCrateRoot, RefreshCargoProjects,
        RunCargoTarget, ToggleCargoPanel,
    },
    client::parse_notification,
    modal_utils::single_line_editor_with_placeholder,
    protocol::{
        CargoAttach, CargoDetach, CargoManifestParams, CargoModifyFeatures,
        CargoModifyFeaturesParams, CargoProject, CargoProjectsChanged, CargoRefresh,
        CargoRefreshParams, CargoRunTarget, CargoWorkspace, EmptyParams, FeatureState,
    },
};

pub use model::*;

use model::manifest_for_chosen_path;

const CARGO_PANEL_KEY: &str = "CargoPanel";
const MANIFEST_FILE: &str = "Cargo.toml";
const NO_PROJECTS_TEXT: &str = "There are no Cargo projects to display.";
const RUST_LANGUAGE_NAME: &str = "Rust";

pub fn init(cx: &mut App) {
    cx.observe_new(|workspace: &mut Workspace, _, _| {
        workspace.register_action(|workspace, _: &ToggleCargoPanel, window, cx| {
            workspace.toggle_panel_focus::<CargoPanel>(window, cx);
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

#[derive(Serialize, Deserialize)]
struct SerializedCargoPanel {
    #[serde(default)]
    dock: Option<SerializedDock>,
}

pub struct CargoPanel {
    workspace: WeakEntity<Workspace>,
    project: Entity<Project>,
    focus_handle: FocusHandle,
    filter_editor: Entity<Editor>,
    scroll_handle: UniformListScrollHandle,
    tree: CargoTree,
    selected: Option<NodeId>,
    context_menu: Option<(Entity<ContextMenu>, Point<Pixels>, Subscription)>,
    position: DockPosition,
    fetch_task: Task<()>,
    pending_serialization: Task<Option<()>>,
    _subscriptions: Vec<Subscription>,
}

impl CargoPanel {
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
                    .context("loading cargo panel")
                    .log_err()
                    .flatten()
                    .map(|panel| serde_json::from_str::<SerializedCargoPanel>(&panel))
                    .transpose()
                    .log_err()
                    .flatten()
            }
            None => None,
        };

        workspace.update_in(&mut cx, |workspace, window, cx| {
            let panel = Self::new(workspace, window, cx);
            if let Some(dock) = serialized.and_then(|serialized| serialized.dock) {
                panel.update(cx, |panel, cx| {
                    panel.position = dock.into();
                    cx.notify();
                });
            }
            panel
        })
    }

    fn new(
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Entity<Self> {
        let project = workspace.project().clone();
        let workspace_handle = cx.entity().downgrade();
        cx.new(|cx| {
            let filter_editor = single_line_editor_with_placeholder(
                "Filter packages, targets and features…",
                "",
                window,
                cx,
            );
            let filter_subscription =
                cx.subscribe(&filter_editor, |this: &mut Self, editor, event, cx| {
                    if let EditorEvent::BufferEdited = event {
                        let query = editor.read(cx).text(cx);
                        this.tree.set_query(&query);
                        this.autoscroll();
                        cx.notify();
                    }
                });
            let lsp_store = project.read(cx).lsp_store();
            let lsp_subscription = cx.subscribe(&lsp_store, |this, _, event, cx| match event {
                LspStoreEvent::LanguageServerAdded(_, name, _) if *name == ROVER_SERVER_NAME => {
                    this.fetch_projects(cx)
                }
                LspStoreEvent::LanguageServerRemoved(_) => this.fetch_projects(cx),
                _ => {
                    if parse_notification::<CargoProjectsChanged>(event)
                        .and_then(|parsed| parsed.log_err())
                        .is_some()
                    {
                        this.fetch_projects(cx);
                    }
                }
            });

            let mut panel = Self {
                workspace: workspace_handle,
                project,
                focus_handle: cx.focus_handle(),
                filter_editor,
                scroll_handle: UniformListScrollHandle::new(),
                tree: CargoTree::default(),
                selected: None,
                context_menu: None,
                position: DockPosition::Right,
                fetch_task: Task::ready(()),
                pending_serialization: Task::ready(None),
                _subscriptions: vec![filter_subscription, lsp_subscription],
            };
            panel.fetch_projects(cx);
            panel
        })
    }

    pub fn tree(&self) -> &CargoTree {
        &self.tree
    }

    fn serialization_key(workspace: &Workspace) -> Option<String> {
        workspace
            .database_id()
            .map(|id| i64::from(id).to_string())
            .or(workspace.session_id())
            .map(|id| format!("{CARGO_PANEL_KEY}-{id:?}"))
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
        let serialized = SerializedCargoPanel {
            dock: Some(self.position.into()),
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

    fn client(&self, cx: &App) -> Option<RoverClient> {
        RoverClient::for_project(&self.project, None, cx)
    }

    fn fetch_projects(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client(cx) else {
            self.set_projects(Vec::new(), cx);
            self.fetch_task = Task::ready(());
            return;
        };
        let request = client.request::<CargoWorkspace>(EmptyParams {}, cx);
        self.fetch_task = cx.spawn(async move |this, cx| {
            let Some(result) = request.await.log_err() else {
                return;
            };
            this.update(cx, |this, cx| this.set_projects(result.projects, cx))
                .ok();
        });
    }

    fn set_projects(&mut self, projects: Vec<CargoProject>, cx: &mut Context<Self>) {
        self.tree.set_projects(projects);
        cx.notify();
    }

    fn selected_index(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.tree
            .entries()
            .iter()
            .position(|entry| entry.id == *selected)
    }

    fn selected_entry(&self) -> Option<&CargoEntry> {
        self.selected_index().map(|ix| &self.tree.entries()[ix])
    }

    fn selected_project(&self) -> Option<&CargoProject> {
        let entry = self.selected_entry()?;
        self.tree.projects().get(entry.node.project())
    }

    fn select_index(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(entry) = self.tree.entries().get(ix) {
            self.selected = Some(entry.id.clone());
            self.scroll_handle
                .scroll_to_item(ix, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn autoscroll(&mut self) {
        if let Some(ix) = self.selected_index() {
            self.scroll_handle
                .scroll_to_item(ix, ScrollStrategy::Nearest);
        }
    }

    fn select_next(&mut self, _: &menu::SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        let ix = match self.selected_index() {
            Some(ix) => (ix + 1).min(self.tree.entries().len().saturating_sub(1)),
            None => 0,
        };
        self.select_index(ix, cx);
    }

    fn select_previous(
        &mut self,
        _: &menu::SelectPrevious,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ix = match self.selected_index() {
            Some(ix) => ix.saturating_sub(1),
            None => self.tree.entries().len().saturating_sub(1),
        };
        self.select_index(ix, cx);
    }

    fn select_first(&mut self, _: &menu::SelectFirst, _: &mut Window, cx: &mut Context<Self>) {
        self.select_index(0, cx);
    }

    fn select_last(&mut self, _: &menu::SelectLast, _: &mut Window, cx: &mut Context<Self>) {
        self.select_index(self.tree.entries().len().saturating_sub(1), cx);
    }

    fn select_child(&mut self, _: &menu::SelectChild, _: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.selected_index() else {
            return;
        };
        let entry = self.tree.entries()[ix].clone();
        if !entry.expandable {
            return;
        }
        if entry.expanded {
            self.select_index(ix + 1, cx);
        } else {
            self.tree.set_expanded(&entry.id, true);
            cx.notify();
        }
    }

    fn select_parent(&mut self, _: &menu::SelectParent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.selected_index() else {
            return;
        };
        let entry = self.tree.entries()[ix].clone();
        if entry.expanded && !self.tree.is_filtering() {
            self.tree.set_expanded(&entry.id, false);
            cx.notify();
        } else if let Some(parent) = self.tree.entries()[..ix]
            .iter()
            .rposition(|candidate| candidate.depth + 1 == entry.depth)
        {
            self.select_index(parent, cx);
        }
    }

    fn confirm(&mut self, _: &menu::Confirm, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(entry) = self.selected_entry().cloned() {
            self.activate_entry(&entry, window, cx);
        }
    }

    fn activate_entry(&mut self, entry: &CargoEntry, window: &mut Window, cx: &mut Context<Self>) {
        match entry.node {
            CargoNode::Target { .. } => self.run_target(entry.node, window, cx),
            CargoNode::Feature { .. } => self.toggle_feature(entry.node, cx),
            _ if entry.expandable && !self.tree.is_filtering() => {
                self.tree.toggle_expanded(&entry.id);
                cx.notify();
            }
            _ => {}
        }
    }

    fn toggle_expanded(&mut self, id: &NodeId, cx: &mut Context<Self>) {
        self.tree.toggle_expanded(id);
        cx.notify();
    }

    fn expand_all(&mut self, _: &ExpandAllCargoNodes, _: &mut Window, cx: &mut Context<Self>) {
        self.tree.expand_all();
        cx.notify();
    }

    fn collapse_all(&mut self, _: &CollapseAllCargoNodes, _: &mut Window, cx: &mut Context<Self>) {
        self.tree.collapse_all();
        cx.notify();
    }

    fn refresh_all(&mut self, _: &RefreshCargoProjects, _: &mut Window, cx: &mut Context<Self>) {
        self.refresh(None, cx);
    }

    fn refresh(&mut self, manifest_path: Option<String>, cx: &mut Context<Self>) {
        let Some(client) = self.client(cx) else {
            return;
        };
        let request = client.request::<CargoRefresh>(CargoRefreshParams { manifest_path }, cx);
        cx.spawn(async move |this, cx| {
            request.await?;
            this.update(cx, |this, cx| this.fetch_projects(cx))
        })
        .detach_and_log_err(cx);
    }

    fn attach_cargo_toml(
        &mut self,
        _: &AttachCargoToml,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.workspace.upgrade() else {
            return;
        };
        let lister = DirectoryLister::Project(self.project.clone());
        let paths = workspace.update(cx, |workspace, cx| {
            workspace.prompt_for_open_path(
                PathPromptOptions {
                    files: true,
                    directories: true,
                    multiple: false,
                    prompt: Some("Attach".into()),
                },
                lister,
                OpenPathPromptMode::SelectPath,
                window,
                cx,
            )
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = paths
                .await
                .ok()
                .flatten()
                .and_then(|result| result.paths.into_iter().next())
            else {
                return Ok(());
            };
            let manifest_path = manifest_for_chosen_path(&path)
                .to_string_lossy()
                .into_owned();
            let request = this.update(cx, |this, cx| {
                this.client(cx).map(|client| {
                    client.request::<CargoAttach>(CargoManifestParams { manifest_path }, cx)
                })
            })?;
            let result = request
                .ok_or_else(|| anyhow!("The Rover language server is not running"))?
                .await?;
            this.update(cx, |this, cx| this.fetch_projects(cx))?;
            if result.attached {
                Ok(())
            } else {
                Err(anyhow!(result.error.unwrap_or_else(|| {
                    "This Cargo package is already a part of an attached workspace".to_string()
                })))
            }
        })
        .detach_and_prompt_err(
            "Unable to attach Cargo project",
            window,
            cx,
            |error, _, _| Some(error.to_string()),
        );
    }

    fn detach_cargo_project(
        &mut self,
        _: &DetachCargoProject,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(manifest_path) = self
            .selected_project()
            .map(|project| project.manifest_path.clone())
        else {
            return;
        };
        let Some(client) = self.client(cx) else {
            return;
        };
        let request = client.request::<CargoDetach>(CargoManifestParams { manifest_path }, cx);
        cx.spawn(async move |this, cx| {
            request.await?;
            this.update(cx, |this, cx| this.fetch_projects(cx))
        })
        .detach_and_log_err(cx);
    }

    fn toggle_feature(&mut self, node: CargoNode, cx: &mut Context<Self>) {
        if let Some(params) = self.tree.feature_toggle_request(node) {
            self.modify_features(params, cx);
        }
    }

    fn set_all_features(&mut self, state: FeatureState, cx: &mut Context<Self>) {
        let Some((project, package)) = self
            .selected_entry()
            .and_then(|entry| self.tree.features_owner(entry.node))
        else {
            return;
        };
        if let Some(params) = self.tree.all_features_request(project, package, state) {
            self.modify_features(params, cx);
        }
    }

    fn enable_all_features(
        &mut self,
        _: &EnableAllFeatures,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_all_features(FeatureState::Enabled, cx);
    }

    fn disable_all_features(
        &mut self,
        _: &DisableAllFeatures,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_all_features(FeatureState::Disabled, cx);
    }

    fn modify_features(&mut self, params: CargoModifyFeaturesParams, cx: &mut Context<Self>) {
        let Some(client) = self.client(cx) else {
            return;
        };
        let request = client.request::<CargoModifyFeatures>(params, cx);
        cx.spawn(async move |this, cx| {
            let result = request.await;
            this.update(cx, |this, cx| this.fetch_projects(cx))?;
            result.map(drop)
        })
        .detach_and_log_err(cx);
    }

    fn run_selected_target(
        &mut self,
        _: &RunCargoTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(entry) = self.selected_entry() {
            self.run_target(entry.node, window, cx);
        }
    }

    fn run_target(&mut self, node: CargoNode, window: &mut Window, cx: &mut Context<Self>) {
        let Some(params) = self.tree.run_target_request(node) else {
            return;
        };
        let Some(client) = self.client(cx) else {
            return;
        };
        let target_name = params.target_name.clone();
        let server = client.server_id();
        let request = client.request::<CargoRunTarget>(params, cx);
        let workspace = self.workspace.clone();
        cx.spawn_in(window, async move |_, cx| {
            let runnable = request.await?.with_context(|| {
                format!("Can't create launch command for `{target_name}` target")
            })?;
            let template = runnable_to_task_template(runnable.label, runnable.args);
            workspace.update_in(cx, |workspace, window, cx| {
                workspace.schedule_task(
                    TaskSourceKind::Lsp {
                        language_name: RUST_LANGUAGE_NAME.into(),
                        server,
                    },
                    &template,
                    &TaskContext::default(),
                    false,
                    window,
                    cx,
                );
            })
        })
        .detach_and_log_err(cx);
    }

    fn open_cargo_toml(&mut self, _: &OpenCargoToml, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.selected_entry() else {
            return;
        };
        let manifest = match entry.node {
            CargoNode::WorkspaceMember { project, member } => self
                .tree
                .package(project, PackageRef::Member(member))
                .map(|package| package.manifest_path.clone()),
            node => self
                .tree
                .projects()
                .get(node.project())
                .map(|project| project.manifest_path.clone()),
        };
        if let Some(manifest) = manifest {
            self.open_path(PathBuf::from(manifest), window, cx);
        }
    }

    fn open_crate_root(&mut self, _: &OpenCrateRoot, window: &mut Window, cx: &mut Context<Self>) {
        let crate_root = self
            .selected_entry()
            .and_then(|entry| self.tree.target(entry.node))
            .map(|(_, _, target)| PathBuf::from(&target.crate_root));
        if let Some(crate_root) = crate_root {
            self.open_path(crate_root, window, cx);
        }
    }

    fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.workspace
            .update(cx, |workspace, cx| {
                workspace
                    .open_abs_path(path, OpenOptions::default(), window, cx)
                    .detach_and_log_err(cx);
            })
            .ok();
    }
}

impl Focusable for CargoPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EventEmitter<PanelEvent> for CargoPanel {}

impl Panel for CargoPanel {
    fn persistent_name() -> &'static str {
        "Cargo Panel"
    }

    fn panel_key() -> &'static str {
        CARGO_PANEL_KEY
    }

    fn position(&self, _: &Window, _: &App) -> DockPosition {
        self.position
    }

    fn position_is_valid(&self, position: DockPosition) -> bool {
        matches!(position, DockPosition::Left | DockPosition::Right)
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
        Some(IconName::Box)
    }

    fn icon_tooltip(&self, _: &Window, _: &App) -> Option<&'static str> {
        Some("Cargo")
    }

    fn toggle_action(&self) -> Box<dyn Action> {
        Box::new(ToggleCargoPanel)
    }

    fn activation_priority(&self) -> u32 {
        8
    }
}
