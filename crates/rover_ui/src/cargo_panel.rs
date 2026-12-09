//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/toolwindow/CargoToolWindow.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/toolwindow/CargoProjectTreeStructure.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/toolwindow/CargoProjectsTree.kt
//!
//! The Cargo workspace and features panel.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow};
use collections::HashSet;
use db::kvp::KeyValueStore;
use editor::{Editor, EditorEvent};
use gpui::{
    Action, AsyncWindowContext, ClickEvent, DismissEvent, Entity, EventEmitter, FocusHandle,
    Focusable, KeyContext, MouseDownEvent, PathPromptOptions, Point, ScrollStrategy, Subscription,
    Task, UniformListScrollHandle, WeakEntity, anchored, deferred, uniform_list,
};
use project::{
    DirectoryLister, Project, TaskSourceKind,
    lsp_store::{
        LspStoreEvent, lsp_ext_command::runnable_to_task_template, rover_ext::ROVER_SERVER_NAME,
    },
};
use serde::{Deserialize, Serialize};
use task::TaskContext;
use ui::{
    Checkbox, ContextMenu, Indicator, ToggleState, Tooltip, TreeViewItem, WithScrollbar, prelude::*,
};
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
    protocol::{
        CargoAttach, CargoDetach, CargoFeature, CargoManifestParams, CargoModifyFeatures,
        CargoModifyFeaturesParams, CargoPackage, CargoProject, CargoProjectStatus,
        CargoProjectStatusKind, CargoProjectsChanged, CargoRefresh, CargoRefreshParams,
        CargoRunTarget, CargoRunTargetParams, CargoTarget, CargoTargetKind, CargoWorkspace,
        EmptyParams, FeatureState,
    },
};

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

/// The package a node belongs to: the root package of its Cargo project or one of the
/// project's workspace members.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageRef {
    Root,
    Member(usize),
}

/// A node of the Cargo tree, addressing the data it shows by indices into
/// [`CargoTree::projects`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CargoNode {
    Project {
        project: usize,
    },
    WorkspaceMember {
        project: usize,
        member: usize,
    },
    Targets {
        project: usize,
        package: PackageRef,
    },
    Target {
        project: usize,
        package: PackageRef,
        target: usize,
    },
    Features {
        project: usize,
        package: PackageRef,
    },
    Feature {
        project: usize,
        package: PackageRef,
        feature: usize,
    },
}

impl CargoNode {
    pub fn project(self) -> usize {
        match self {
            CargoNode::Project { project }
            | CargoNode::WorkspaceMember { project, .. }
            | CargoNode::Targets { project, .. }
            | CargoNode::Target { project, .. }
            | CargoNode::Features { project, .. }
            | CargoNode::Feature { project, .. } => project,
        }
    }

    fn is_group(self) -> bool {
        matches!(self, CargoNode::Targets { .. } | CargoNode::Features { .. })
    }
}

/// A stable identity of a node that survives reloads of the Cargo projects, used to keep the
/// expansion state and the selection.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NodeId {
    Project {
        manifest: SharedString,
    },
    WorkspaceMember {
        manifest: SharedString,
        package: SharedString,
    },
    Targets {
        manifest: SharedString,
        package: SharedString,
    },
    Target {
        manifest: SharedString,
        package: SharedString,
        name: SharedString,
        kind: CargoTargetKind,
    },
    Features {
        manifest: SharedString,
        package: SharedString,
    },
    Feature {
        manifest: SharedString,
        package: SharedString,
        name: SharedString,
    },
}

#[derive(Clone, Debug)]
struct TreeNode {
    id: NodeId,
    node: CargoNode,
    name: SharedString,
    children: Vec<TreeNode>,
}

impl TreeNode {
    fn matches(&self, query: &str) -> bool {
        !self.node.is_group() && self.name.to_lowercase().contains(query)
    }

    fn has_matching_descendant(&self, query: &str) -> bool {
        self.children
            .iter()
            .any(|child| child.matches(query) || child.has_matching_descendant(query))
    }
}

/// A visible row of the flattened Cargo tree.
#[derive(Clone, Debug, PartialEq)]
pub struct CargoEntry {
    pub id: NodeId,
    pub node: CargoNode,
    pub name: SharedString,
    pub depth: usize,
    pub expandable: bool,
    pub expanded: bool,
}

/// The Cargo projects reported by the server, arranged as an expandable and filterable tree.
#[derive(Default)]
pub struct CargoTree {
    projects: Vec<CargoProject>,
    roots: Vec<TreeNode>,
    entries: Vec<CargoEntry>,
    expanded: HashSet<NodeId>,
    seen_projects: HashSet<SharedString>,
    query: String,
}

impl CargoTree {
    pub fn projects(&self) -> &[CargoProject] {
        &self.projects
    }

    pub fn entries(&self) -> &[CargoEntry] {
        &self.entries
    }

    /// Replaces the shown projects. Projects that appear for the first time start expanded.
    pub fn set_projects(&mut self, projects: Vec<CargoProject>) {
        for project in &projects {
            let manifest = SharedString::from(project.manifest_path.clone());
            if self.seen_projects.insert(manifest.clone()) {
                self.expanded.insert(NodeId::Project { manifest });
            }
        }
        self.projects = projects;
        self.roots = build_tree(&self.projects);
        self.flatten();
    }

    pub fn set_query(&mut self, query: &str) {
        let query = query.trim().to_lowercase();
        if query != self.query {
            self.query = query;
            self.flatten();
        }
    }

    pub fn is_filtering(&self) -> bool {
        !self.query.is_empty()
    }

    pub fn set_expanded(&mut self, id: &NodeId, expanded: bool) {
        let changed = if expanded {
            self.expanded.insert(id.clone())
        } else {
            self.expanded.remove(id)
        };
        if changed {
            self.flatten();
        }
    }

    pub fn toggle_expanded(&mut self, id: &NodeId) {
        let expanded = self.expanded.contains(id);
        self.set_expanded(id, !expanded);
    }

    pub fn expand_all(&mut self) {
        fn collect(nodes: &[TreeNode], expanded: &mut HashSet<NodeId>) {
            for node in nodes.iter().filter(|node| !node.children.is_empty()) {
                expanded.insert(node.id.clone());
                collect(&node.children, expanded);
            }
        }
        collect(&self.roots, &mut self.expanded);
        self.flatten();
    }

    pub fn collapse_all(&mut self) {
        self.expanded.clear();
        self.flatten();
    }

    pub fn package(&self, project: usize, package: PackageRef) -> Option<&CargoPackage> {
        package_of(self.projects.get(project)?, package)
    }

    pub fn target(&self, node: CargoNode) -> Option<(&CargoProject, &CargoPackage, &CargoTarget)> {
        let CargoNode::Target {
            project,
            package,
            target,
        } = node
        else {
            return None;
        };
        let project = self.projects.get(project)?;
        let package = package_of(project, package)?;
        Some((project, package, package.targets.get(target)?))
    }

    pub fn feature(&self, node: CargoNode) -> Option<&CargoFeature> {
        let CargoNode::Feature {
            project,
            package,
            feature,
        } = node
        else {
            return None;
        };
        self.package(project, package)?.features.get(feature)
    }

    /// The package whose features a Features header, a Feature or a package node refers to.
    pub fn features_owner(&self, node: CargoNode) -> Option<(usize, PackageRef)> {
        let owner = match node {
            CargoNode::Features { project, package }
            | CargoNode::Feature {
                project, package, ..
            } => (project, package),
            CargoNode::WorkspaceMember { project, member } => (project, PackageRef::Member(member)),
            CargoNode::Project { project } => {
                self.projects.get(project)?.root_package.as_ref()?;
                (project, PackageRef::Root)
            }
            CargoNode::Targets { .. } | CargoNode::Target { .. } => return None,
        };
        let (project, package) = owner;
        self.package(project, package)
            .is_some_and(|package| !package.features.is_empty())
            .then_some(owner)
    }

    /// The request flipping the state of the feature shown by `node`.
    pub fn feature_toggle_request(&self, node: CargoNode) -> Option<CargoModifyFeaturesParams> {
        let feature = self.feature(node)?;
        let project = &self.projects[node.project()];
        let CargoNode::Feature { package, .. } = node else {
            return None;
        };
        let package = package_of(project, package)?;
        let state = match feature.state {
            FeatureState::Enabled => FeatureState::Disabled,
            FeatureState::Disabled => FeatureState::Enabled,
        };
        Some(CargoModifyFeaturesParams {
            manifest_path: project.manifest_path.clone(),
            package_id: package.id.clone(),
            features: vec![feature.name.clone()],
            state,
        })
    }

    /// The request switching every feature of a package to `state`, or `None` when they all
    /// are in that state already.
    pub fn all_features_request(
        &self,
        project: usize,
        package: PackageRef,
        state: FeatureState,
    ) -> Option<CargoModifyFeaturesParams> {
        let cargo_project = self.projects.get(project)?;
        let package = package_of(cargo_project, package)?;
        let features: Vec<String> = package
            .features
            .iter()
            .filter(|feature| feature.state != state)
            .map(|feature| feature.name.clone())
            .collect();
        (!features.is_empty()).then(|| CargoModifyFeaturesParams {
            manifest_path: cargo_project.manifest_path.clone(),
            package_id: package.id.clone(),
            features,
            state,
        })
    }

    /// The request resolving the command that runs, tests or builds the target shown by `node`.
    pub fn run_target_request(&self, node: CargoNode) -> Option<CargoRunTargetParams> {
        let (project, package, target) = self.target(node)?;
        launch_command(target.kind)?;
        Some(CargoRunTargetParams {
            manifest_path: project.manifest_path.clone(),
            package_name: package.name.clone(),
            target_name: target.name.clone(),
            target_kind: target.kind,
        })
    }

    fn flatten(&mut self) {
        self.entries.clear();
        for root in &self.roots {
            flatten_node(
                root,
                0,
                &self.expanded,
                &self.query,
                false,
                &mut self.entries,
            );
        }
    }
}

fn package_of(project: &CargoProject, package: PackageRef) -> Option<&CargoPackage> {
    match package {
        PackageRef::Root => project.root_package.as_ref(),
        PackageRef::Member(ix) => project.workspace_members.get(ix),
    }
}

fn build_tree(projects: &[CargoProject]) -> Vec<TreeNode> {
    let mut roots: Vec<TreeNode> = projects
        .iter()
        .enumerate()
        .map(|(ix, project)| project_node(ix, project))
        .collect();
    roots.sort_by(|a, b| a.name.cmp(&b.name));
    roots
}

fn project_node(project_ix: usize, project: &CargoProject) -> TreeNode {
    let manifest = SharedString::from(project.manifest_path.clone());
    let mut children = Vec::new();
    if let Some(root) = &project.root_package {
        children.extend(package_children(
            project_ix,
            &manifest,
            PackageRef::Root,
            root,
        ));
    }
    let mut members: Vec<(usize, &CargoPackage)> = project
        .workspace_members
        .iter()
        .enumerate()
        .filter(|(_, member)| {
            project
                .root_package
                .as_ref()
                .is_none_or(|root| root.id != member.id)
        })
        .collect();
    members.sort_by(|(_, a), (_, b)| a.name.cmp(&b.name));
    children.extend(members.into_iter().map(|(ix, member)| TreeNode {
        id: NodeId::WorkspaceMember {
            manifest: manifest.clone(),
            package: member.id.clone().into(),
        },
        node: CargoNode::WorkspaceMember {
            project: project_ix,
            member: ix,
        },
        name: member.name.clone().into(),
        children: package_children(project_ix, &manifest, PackageRef::Member(ix), member),
    }));
    TreeNode {
        id: NodeId::Project { manifest },
        node: CargoNode::Project {
            project: project_ix,
        },
        name: project.presentable_name.clone().into(),
        children,
    }
}

fn package_children(
    project: usize,
    manifest: &SharedString,
    package_ref: PackageRef,
    package: &CargoPackage,
) -> Vec<TreeNode> {
    let package_id = SharedString::from(package.id.clone());

    let mut targets: Vec<(usize, &CargoTarget)> = package.targets.iter().enumerate().collect();
    targets.sort_by(|(_, a), (_, b)| a.name.cmp(&b.name));
    let mut children = vec![TreeNode {
        id: NodeId::Targets {
            manifest: manifest.clone(),
            package: package_id.clone(),
        },
        node: CargoNode::Targets {
            project,
            package: package_ref,
        },
        name: "targets".into(),
        children: targets
            .into_iter()
            .map(|(ix, target)| TreeNode {
                id: NodeId::Target {
                    manifest: manifest.clone(),
                    package: package_id.clone(),
                    name: target.name.clone().into(),
                    kind: target.kind,
                },
                node: CargoNode::Target {
                    project,
                    package: package_ref,
                    target: ix,
                },
                name: target.name.clone().into(),
                children: Vec::new(),
            })
            .collect(),
    }];

    if !package.features.is_empty() {
        let mut features: Vec<(usize, &CargoFeature)> =
            package.features.iter().enumerate().collect();
        features.sort_by(|(_, a), (_, b)| a.name.cmp(&b.name));
        children.push(TreeNode {
            id: NodeId::Features {
                manifest: manifest.clone(),
                package: package_id.clone(),
            },
            node: CargoNode::Features {
                project,
                package: package_ref,
            },
            name: "features".into(),
            children: features
                .into_iter()
                .map(|(ix, feature)| TreeNode {
                    id: NodeId::Feature {
                        manifest: manifest.clone(),
                        package: package_id.clone(),
                        name: feature.name.clone().into(),
                    },
                    node: CargoNode::Feature {
                        project,
                        package: package_ref,
                        feature: ix,
                    },
                    name: feature.name.clone().into(),
                    children: Vec::new(),
                })
                .collect(),
        });
    }
    children
}

/// Pushes the visible rows of `node` and its descendants. While filtering, a node is shown when
/// it, one of its ancestors or one of its descendants matches the query, and everything shown
/// is expanded.
fn flatten_node(
    node: &TreeNode,
    depth: usize,
    expanded: &HashSet<NodeId>,
    query: &str,
    ancestor_matches: bool,
    entries: &mut Vec<CargoEntry>,
) {
    let filtering = !query.is_empty();
    let matches = filtering && (ancestor_matches || node.matches(query));
    if filtering && !matches && !node.has_matching_descendant(query) {
        return;
    }
    let expandable = !node.children.is_empty();
    let is_expanded = expandable && (filtering || expanded.contains(&node.id));
    entries.push(CargoEntry {
        id: node.id.clone(),
        node: node.node,
        name: node.name.clone(),
        depth,
        expandable,
        expanded: is_expanded,
    });
    if is_expanded {
        for child in &node.children {
            flatten_node(child, depth + 1, expanded, query, matches, entries);
        }
    }
}

/// The Cargo subcommand that launches a target of the given kind.
pub fn launch_command(kind: CargoTargetKind) -> Option<&'static str> {
    match kind {
        CargoTargetKind::Bin | CargoTargetKind::ExampleBin => Some("run"),
        CargoTargetKind::Lib | CargoTargetKind::ExampleLib => Some("build"),
        CargoTargetKind::Test => Some("test"),
        CargoTargetKind::Bench => Some("bench"),
        CargoTargetKind::CustomBuild => None,
    }
}

/// The name Cargo uses for a target kind.
pub fn target_kind_name(kind: CargoTargetKind) -> &'static str {
    match kind {
        CargoTargetKind::Lib => "lib",
        CargoTargetKind::Bin => "bin",
        CargoTargetKind::Test => "test",
        CargoTargetKind::ExampleBin | CargoTargetKind::ExampleLib => "example",
        CargoTargetKind::Bench => "bench",
        CargoTargetKind::CustomBuild => "custom-build",
    }
}

pub fn target_tooltip(target: &CargoTarget) -> String {
    format!(
        "{} target `{}`",
        capitalize(target_kind_name(target.kind)),
        target.name
    )
}

pub fn target_icon(kind: CargoTargetKind) -> IconName {
    match kind {
        CargoTargetKind::Lib => IconName::Blocks,
        CargoTargetKind::Bin => IconName::Binary,
        CargoTargetKind::Test => IconName::Check,
        CargoTargetKind::Bench => IconName::CountdownTimer,
        CargoTargetKind::ExampleBin | CargoTargetKind::ExampleLib => IconName::FileCode,
        CargoTargetKind::CustomBuild => IconName::ToolHammer,
    }
}

/// How the update status of a Cargo project is shown: the color of its indicator and the
/// tooltip of the project node.
pub fn status_presentation(status: &CargoProjectStatus) -> (Color, SharedString) {
    match status.kind {
        CargoProjectStatusKind::UpToDate => (Color::Success, "Project is up-to-date".into()),
        CargoProjectStatusKind::NeedsUpdate => (Color::Muted, "Project needs update".into()),
        CargoProjectStatusKind::UpdateFailed => (
            Color::Error,
            status
                .reason
                .clone()
                .unwrap_or_else(|| "Project update failed".to_string())
                .into(),
        ),
    }
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The manifest to attach for a path chosen in the file picker: the path itself when it is a
/// `Cargo.toml`, otherwise the `Cargo.toml` of the chosen directory.
fn manifest_for_chosen_path(path: &Path) -> PathBuf {
    if path.file_name().is_some_and(|name| name == MANIFEST_FILE) {
        path.to_path_buf()
    } else {
        path.join(MANIFEST_FILE)
    }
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
            let filter_editor = cx.new(|cx| {
                let mut editor = Editor::single_line(window, cx);
                editor.set_placeholder_text("Filter packages, targets and features…", window, cx);
                editor
            });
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

    fn on_entry_click(
        &mut self,
        ix: usize,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.tree.entries().get(ix).cloned() else {
            return;
        };
        self.selected = Some(entry.id.clone());
        if !event.is_keyboard() {
            window.focus(&self.focus_handle, cx);
        }
        if event.click_count() > 1 {
            self.activate_entry(&entry, window, cx);
        }
        cx.notify();
    }

    fn deploy_context_menu(
        &mut self,
        position: Point<Pixels>,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.tree.entries().get(ix).cloned() else {
            return;
        };
        self.selected = Some(entry.id.clone());
        let focus_handle = self.focus_handle.clone();
        let this = cx.entity().downgrade();
        let context_menu = match entry.node {
            CargoNode::Project { project } => {
                let manifest_path = self.tree.projects()[project].manifest_path.clone();
                ContextMenu::build(window, cx, move |menu, _, _| {
                    menu.context(focus_handle)
                        .entry("Refresh Project", None, move |_, cx| {
                            let manifest_path = manifest_path.clone();
                            this.update(cx, |this, cx| this.refresh(Some(manifest_path), cx))
                                .ok();
                        })
                        .action("Open Cargo.toml", OpenCargoToml.boxed_clone())
                        .separator()
                        .action("Detach Project", DetachCargoProject.boxed_clone())
                })
            }
            CargoNode::Target { .. } => {
                let run_label = self
                    .tree
                    .target(entry.node)
                    .and_then(|(_, _, target)| launch_command(target.kind))
                    .map(capitalize);
                ContextMenu::build(window, cx, move |menu, _, _| {
                    menu.context(focus_handle)
                        .when_some(run_label, |menu, label| {
                            menu.action(label, RunCargoTarget.boxed_clone())
                        })
                        .action("Open Crate Root", OpenCrateRoot.boxed_clone())
                })
            }
            CargoNode::Features { .. } => ContextMenu::build(window, cx, move |menu, _, _| {
                menu.context(focus_handle)
                    .action("Enable All Features", EnableAllFeatures.boxed_clone())
                    .action("Disable All Features", DisableAllFeatures.boxed_clone())
            }),
            CargoNode::WorkspaceMember { .. } => {
                ContextMenu::build(window, cx, move |menu, _, _| {
                    menu.context(focus_handle)
                        .action("Open Cargo.toml", OpenCargoToml.boxed_clone())
                })
            }
            CargoNode::Targets { .. } | CargoNode::Feature { .. } => {
                cx.notify();
                return;
            }
        };
        window.focus(&context_menu.focus_handle(cx), cx);
        let subscription = cx.subscribe(&context_menu, |this, _, _: &DismissEvent, cx| {
            this.context_menu.take();
            cx.notify();
        });
        self.context_menu = Some((context_menu, position, subscription));
        cx.notify();
    }

    fn render_entry(&self, ix: usize, entry: &CargoEntry, cx: &mut Context<Self>) -> AnyElement {
        let selected = self.selected.as_ref() == Some(&entry.id);
        let mut icon = IconName::Box;
        let mut tooltip = None;
        let mut indicator = None;
        let mut checkbox = None;
        let mut detail = None;
        match entry.node {
            CargoNode::Project { project } => {
                let (color, text) = status_presentation(&self.tree.projects()[project].status);
                indicator = Some(Indicator::dot().color(color));
                tooltip = Some(text);
            }
            CargoNode::WorkspaceMember { .. } => icon = IconName::BoxOpen,
            CargoNode::Targets { .. } => icon = IconName::ListTree,
            CargoNode::Target { .. } => {
                if let Some((_, _, target)) = self.tree.target(entry.node) {
                    icon = target_icon(target.kind);
                    tooltip = Some(target_tooltip(target).into());
                }
            }
            CargoNode::Features { .. } => icon = IconName::Settings,
            CargoNode::Feature { .. } => {
                icon = IconName::Hash;
                if let Some(feature) = self.tree.feature(entry.node) {
                    let state = match feature.state {
                        FeatureState::Enabled => ToggleState::Selected,
                        FeatureState::Disabled => ToggleState::Unselected,
                    };
                    let node = entry.node;
                    checkbox = Some(Checkbox::new(("cargo-feature", ix), state).on_click(
                        cx.listener(move |this, _, _, cx| this.toggle_feature(node, cx)),
                    ));
                    if !feature.deps.is_empty() {
                        detail = Some(feature.deps.join(", "));
                    }
                }
            }
        }

        let id = entry.id.clone();
        let item = TreeViewItem::new(("cargo-entry-item", ix), entry.name.clone())
            .root_item(entry.expandable)
            .expanded(entry.expanded)
            .toggle_state(selected)
            .on_toggle(cx.listener(move |this, _, _, cx| this.toggle_expanded(&id, cx)))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.on_entry_click(ix, event, window, cx)
            }))
            .on_secondary_mouse_down(cx.listener(
                move |this, event: &MouseDownEvent, window, cx| {
                    this.deploy_context_menu(event.position, ix, window, cx)
                },
            ))
            .when_some(tooltip, |item, tooltip| {
                item.tooltip(Tooltip::text(tooltip))
            });

        h_flex()
            .id(("cargo-entry", ix))
            .w_full()
            .pl(px(12. * entry.depth as f32))
            .pr_2()
            .gap_1()
            .child(Icon::new(icon).size(IconSize::Small).color(Color::Muted))
            .children(checkbox)
            .child(div().flex_1().min_w_0().overflow_hidden().child(item))
            .children(detail.map(|detail| {
                Label::new(detail)
                    .size(LabelSize::Small)
                    .color(Color::Muted)
                    .truncate()
            }))
            .children(indicator)
            .into_any_element()
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let has_projects = !self.tree.projects().is_empty();
        let has_selected_project = self.selected_project().is_some();
        let focus_handle = self.focus_handle.clone();
        let button =
            |id: &'static str, icon: IconName, title: &'static str, action: &dyn Action| {
                IconButton::new(id, icon)
                    .icon_size(IconSize::Small)
                    .tooltip(Tooltip::for_action_title_in(title, action, &focus_handle))
            };
        v_flex()
            .p_1()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().colors().border)
            .child(
                h_flex()
                    .gap_0p5()
                    .child(
                        button(
                            "cargo-refresh",
                            IconName::RotateCw,
                            "Refresh All Cargo Projects",
                            &RefreshCargoProjects,
                        )
                        .disabled(!has_projects)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.refresh_all(&RefreshCargoProjects, window, cx)
                        })),
                    )
                    .child(
                        button(
                            "cargo-attach",
                            IconName::Plus,
                            "Attach Cargo.toml",
                            &AttachCargoToml,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.attach_cargo_toml(&AttachCargoToml, window, cx)
                        })),
                    )
                    .child(
                        button(
                            "cargo-detach",
                            IconName::Trash,
                            "Detach Selected Cargo Project",
                            &DetachCargoProject,
                        )
                        .disabled(!has_selected_project)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.detach_cargo_project(&DetachCargoProject, window, cx)
                        })),
                    )
                    .child(div().flex_1())
                    .child(
                        button(
                            "cargo-expand-all",
                            IconName::ChevronUpDown,
                            "Expand All",
                            &ExpandAllCargoNodes,
                        )
                        .disabled(!has_projects)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.expand_all(&ExpandAllCargoNodes, window, cx)
                        })),
                    )
                    .child(
                        button(
                            "cargo-collapse-all",
                            IconName::ChevronDownUp,
                            "Collapse All",
                            &CollapseAllCargoNodes,
                        )
                        .disabled(!has_projects)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.collapse_all(&CollapseAllCargoNodes, window, cx)
                        })),
                    ),
            )
            .child(
                h_flex()
                    .px_1()
                    .py_0p5()
                    .gap_1()
                    .rounded_sm()
                    .border_1()
                    .border_color(cx.theme().colors().border_variant)
                    .child(
                        Icon::new(IconName::MagnifyingGlass)
                            .size(IconSize::Small)
                            .color(Color::Muted),
                    )
                    .child(self.filter_editor.clone()),
            )
    }

    fn render_empty_state(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .p_4()
            .gap_2()
            .items_center()
            .justify_center()
            .child(Label::new(NO_PROJECTS_TEXT).color(Color::Muted))
            .child(
                Button::new("cargo-attach-empty", "Attach Cargo.toml").on_click(cx.listener(
                    |this, _, window, cx| this.attach_cargo_toml(&AttachCargoToml, window, cx),
                )),
            )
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

impl Render for CargoPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut key_context = KeyContext::new_with_defaults(cx.platform_info().os);
        key_context.add(CARGO_PANEL_KEY);
        key_context.add("menu");

        let content = if self.tree.projects().is_empty() {
            self.render_empty_state(cx).into_any_element()
        } else if self.tree.entries().is_empty() {
            v_flex()
                .size_full()
                .p_4()
                .items_center()
                .child(Label::new("No matches").color(Color::Muted))
                .into_any_element()
        } else {
            div()
                .flex_1()
                .size_full()
                .child(
                    uniform_list(
                        "cargo-entries",
                        self.tree.entries().len(),
                        cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                            let entries = this.tree.entries()[range.clone()].to_vec();
                            range
                                .zip(entries)
                                .map(|(ix, entry)| this.render_entry(ix, &entry, cx))
                                .collect()
                        }),
                    )
                    .size_full()
                    .px_1()
                    .track_scroll(&self.scroll_handle),
                )
                .vertical_scrollbar_for(&self.scroll_handle, window, cx)
                .into_any_element()
        };

        v_flex()
            .id("cargo-panel")
            .key_context(key_context)
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(cx.theme().colors().panel_background)
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_previous))
            .on_action(cx.listener(Self::select_first))
            .on_action(cx.listener(Self::select_last))
            .on_action(cx.listener(Self::select_child))
            .on_action(cx.listener(Self::select_parent))
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::refresh_all))
            .on_action(cx.listener(Self::attach_cargo_toml))
            .on_action(cx.listener(Self::detach_cargo_project))
            .on_action(cx.listener(Self::expand_all))
            .on_action(cx.listener(Self::collapse_all))
            .on_action(cx.listener(Self::enable_all_features))
            .on_action(cx.listener(Self::disable_all_features))
            .on_action(cx.listener(Self::run_selected_target))
            .on_action(cx.listener(Self::open_cargo_toml))
            .on_action(cx.listener(Self::open_crate_root))
            .child(self.render_toolbar(cx))
            .child(content)
            .children(self.context_menu.as_ref().map(|(menu, position, _)| {
                deferred(
                    anchored()
                        .position(*position)
                        .anchor(gpui::Anchor::TopLeft)
                        .child(menu.clone()),
                )
                .with_priority(1)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::CargoFeature;

    fn target(name: &str, kind: CargoTargetKind) -> CargoTarget {
        CargoTarget {
            name: name.to_string(),
            kind,
            crate_root: format!("/w/src/{name}.rs"),
            launch_command: None,
        }
    }

    fn feature(name: &str, state: FeatureState, deps: &[&str]) -> CargoFeature {
        CargoFeature {
            name: name.to_string(),
            state,
            deps: deps.iter().map(|dep| dep.to_string()).collect(),
        }
    }

    fn package(
        name: &str,
        root: &str,
        targets: Vec<CargoTarget>,
        features: Vec<CargoFeature>,
    ) -> CargoPackage {
        CargoPackage {
            id: format!("{name} 0.1.0"),
            name: name.to_string(),
            manifest_path: format!("{root}/Cargo.toml"),
            targets,
            features,
        }
    }

    fn project(
        name: &str,
        status: CargoProjectStatusKind,
        root_package: Option<CargoPackage>,
        workspace_members: Vec<CargoPackage>,
    ) -> CargoProject {
        CargoProject {
            manifest_path: format!("/{name}/Cargo.toml"),
            presentable_name: name.to_string(),
            status: CargoProjectStatus {
                kind: status,
                reason: None,
            },
            root_package,
            workspace_members,
        }
    }

    fn targets_project() -> CargoProject {
        let foo = package(
            "foo",
            "/foo",
            vec![
                target("foo", CargoTargetKind::Bin),
                target("test", CargoTargetKind::Test),
                target("build-script-build", CargoTargetKind::CustomBuild),
                target("foo", CargoTargetKind::Lib),
                target("lib_example", CargoTargetKind::ExampleLib),
                target("example", CargoTargetKind::ExampleBin),
                target("bench", CargoTargetKind::Bench),
            ],
            Vec::new(),
        );
        project(
            "foo",
            CargoProjectStatusKind::UpToDate,
            Some(foo.clone()),
            vec![foo],
        )
    }

    fn workspace_project() -> CargoProject {
        let foo = package(
            "foo",
            "/foo",
            vec![target("foo", CargoTargetKind::Bin)],
            vec![
                feature("std", FeatureState::Enabled, &[]),
                feature("default", FeatureState::Enabled, &["std"]),
            ],
        );
        let zed = package(
            "zed",
            "/foo/zed",
            vec![target("zed", CargoTargetKind::Lib)],
            vec![feature("serde", FeatureState::Disabled, &["dep:serde"])],
        );
        let bar = package(
            "bar",
            "/foo/bar",
            vec![target("bar", CargoTargetKind::Bin)],
            Vec::new(),
        );
        project(
            "foo",
            CargoProjectStatusKind::UpToDate,
            Some(foo.clone()),
            vec![zed, foo, bar],
        )
    }

    fn to_test_string(tree: &CargoTree, entry: &CargoEntry) -> String {
        let text = match entry.node {
            CargoNode::Project { .. } => "Project".to_string(),
            CargoNode::WorkspaceMember { .. } => format!("WorkspaceMember({})", entry.name),
            CargoNode::Targets { .. } => "Targets".to_string(),
            CargoNode::Target { .. } => {
                let (_, _, target) = tree.target(entry.node).unwrap();
                format!("Target({}[{}])", target.name, target_kind_name(target.kind))
            }
            CargoNode::Features { .. } => "Features".to_string(),
            CargoNode::Feature { .. } => {
                let feature = tree.feature(entry.node).unwrap();
                let mark = match feature.state {
                    FeatureState::Enabled => "x",
                    FeatureState::Disabled => " ",
                };
                format!("Feature([{mark}] {})", feature.name)
            }
        };
        format!("{}{text}", " ".repeat(entry.depth))
    }

    fn render(tree: &CargoTree) -> String {
        tree.entries()
            .iter()
            .map(|entry| to_test_string(tree, entry))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn find(tree: &CargoTree, name: &str) -> CargoEntry {
        tree.entries()
            .iter()
            .find(|entry| entry.name.as_ref() == name)
            .cloned()
            .unwrap_or_else(|| panic!("no entry named {name}"))
    }

    #[test]
    fn flattens_targets_sorted_by_name() {
        let mut tree = CargoTree::default();
        tree.set_projects(vec![targets_project()]);
        assert_eq!(render(&tree), "Project\n Targets");
        tree.expand_all();
        assert_eq!(
            render(&tree),
            "\
Project
 Targets
  Target(bench[bench])
  Target(build-script-build[custom-build])
  Target(example[example])
  Target(foo[bin])
  Target(foo[lib])
  Target(lib_example[example])
  Target(test[test])"
        );
    }

    #[test]
    fn flattens_workspace_members_and_features() {
        let mut tree = CargoTree::default();
        tree.set_projects(vec![workspace_project()]);
        tree.expand_all();
        assert_eq!(
            render(&tree),
            "\
Project
 Targets
  Target(foo[bin])
 Features
  Feature([x] default)
  Feature([x] std)
 WorkspaceMember(bar)
  Targets
   Target(bar[bin])
 WorkspaceMember(zed)
  Targets
   Target(zed[lib])
  Features
   Feature([ ] serde)"
        );

        tree.collapse_all();
        assert_eq!(render(&tree), "Project");
        let project = find(&tree, "foo");
        assert!(project.expandable && !project.expanded);
        tree.toggle_expanded(&project.id);
        assert_eq!(
            render(&tree),
            "\
Project
 Targets
 Features
 WorkspaceMember(bar)
 WorkspaceMember(zed)"
        );
    }

    #[test]
    fn keeps_expansion_across_reloads_and_sorts_projects() {
        let mut tree = CargoTree::default();
        tree.set_projects(vec![workspace_project()]);
        let members = find(&tree, "zed");
        tree.set_expanded(&members.id, true);
        let project = find(&tree, "foo");
        tree.set_expanded(&project.id, false);

        let mut other = targets_project();
        other.manifest_path = "/alpha/Cargo.toml".to_string();
        other.presentable_name = "alpha".to_string();
        tree.set_projects(vec![workspace_project(), other]);
        assert_eq!(render(&tree), "Project\n Targets\nProject");
        assert_eq!(tree.entries()[0].name.as_ref(), "alpha");

        tree.set_expanded(&project.id, true);
        assert!(render(&tree).contains("WorkspaceMember(zed)\n  Targets\n  Features"));
    }

    #[test]
    fn filters_by_name() {
        let mut tree = CargoTree::default();
        tree.set_projects(vec![workspace_project()]);
        tree.collapse_all();

        tree.set_query("SER");
        assert!(tree.is_filtering());
        assert_eq!(
            render(&tree),
            "\
Project
 WorkspaceMember(zed)
  Features
   Feature([ ] serde)"
        );

        tree.set_query("bar");
        assert_eq!(
            render(&tree),
            "\
Project
 WorkspaceMember(bar)
  Targets
   Target(bar[bin])"
        );

        tree.set_query("targets");
        assert_eq!(render(&tree), "");

        tree.set_query("  ");
        assert!(!tree.is_filtering());
        assert_eq!(render(&tree), "Project");
    }

    #[test]
    fn emits_feature_toggle_requests() {
        let mut tree = CargoTree::default();
        tree.set_projects(vec![workspace_project()]);
        tree.expand_all();

        let serde = find(&tree, "serde");
        assert_eq!(
            tree.feature_toggle_request(serde.node),
            Some(CargoModifyFeaturesParams {
                manifest_path: "/foo/Cargo.toml".to_string(),
                package_id: "zed 0.1.0".to_string(),
                features: vec!["serde".to_string()],
                state: FeatureState::Enabled,
            })
        );
        let std = find(&tree, "std");
        assert_eq!(
            tree.feature_toggle_request(std.node).map(|params| (
                params.package_id,
                params.features,
                params.state
            )),
            Some((
                "foo 0.1.0".to_string(),
                vec!["std".to_string()],
                FeatureState::Disabled
            ))
        );
        assert_eq!(tree.feature_toggle_request(find(&tree, "bar").node), None);
    }

    #[test]
    fn emits_all_features_requests() {
        let mut tree = CargoTree::default();
        tree.set_projects(vec![workspace_project()]);
        tree.expand_all();

        let features_header = tree
            .entries()
            .iter()
            .find(|entry| matches!(entry.node, CargoNode::Features { .. }))
            .unwrap()
            .clone();
        let (project, package) = tree.features_owner(features_header.node).unwrap();
        assert_eq!(package, PackageRef::Root);
        assert_eq!(
            tree.all_features_request(project, package, FeatureState::Enabled),
            None
        );
        let disable = tree
            .all_features_request(project, package, FeatureState::Disabled)
            .unwrap();
        assert_eq!(disable.features, ["std", "default"]);
        assert_eq!(disable.state, FeatureState::Disabled);

        let bar = find(&tree, "bar");
        assert_eq!(tree.features_owner(bar.node), None);
        let zed = find(&tree, "zed");
        let (project, package) = tree.features_owner(zed.node).unwrap();
        let enable = tree
            .all_features_request(project, package, FeatureState::Enabled)
            .unwrap();
        assert_eq!(enable.package_id, "zed 0.1.0");
        assert_eq!(enable.features, ["serde"]);
    }

    #[test]
    fn emits_run_target_requests_for_runnable_targets() {
        let mut tree = CargoTree::default();
        tree.set_projects(vec![targets_project()]);
        tree.expand_all();

        let example = find(&tree, "example");
        assert_eq!(
            tree.run_target_request(example.node),
            Some(CargoRunTargetParams {
                manifest_path: "/foo/Cargo.toml".to_string(),
                package_name: "foo".to_string(),
                target_name: "example".to_string(),
                target_kind: CargoTargetKind::ExampleBin,
            })
        );
        let build_script = find(&tree, "build-script-build");
        assert_eq!(tree.run_target_request(build_script.node), None);
        assert_eq!(tree.run_target_request(tree.entries()[0].node), None);

        assert_eq!(launch_command(CargoTargetKind::Bin), Some("run"));
        assert_eq!(launch_command(CargoTargetKind::ExampleLib), Some("build"));
        assert_eq!(launch_command(CargoTargetKind::Test), Some("test"));
        assert_eq!(launch_command(CargoTargetKind::Bench), Some("bench"));
    }

    #[test]
    fn renders_project_status_and_target_tooltips() {
        let up_to_date = CargoProjectStatus {
            kind: CargoProjectStatusKind::UpToDate,
            reason: None,
        };
        assert_eq!(
            status_presentation(&up_to_date),
            (Color::Success, "Project is up-to-date".into())
        );
        let needs_update = CargoProjectStatus {
            kind: CargoProjectStatusKind::NeedsUpdate,
            reason: None,
        };
        assert_eq!(
            status_presentation(&needs_update),
            (Color::Muted, "Project needs update".into())
        );
        let failed = CargoProjectStatus {
            kind: CargoProjectStatusKind::UpdateFailed,
            reason: Some("cargo metadata failed".to_string()),
        };
        assert_eq!(
            status_presentation(&failed),
            (Color::Error, "cargo metadata failed".into())
        );

        assert_eq!(
            target_tooltip(&target("build-script-build", CargoTargetKind::CustomBuild)),
            "Custom-build target `build-script-build`"
        );
        assert_eq!(
            target_tooltip(&target("demo", CargoTargetKind::ExampleLib)),
            "Example target `demo`"
        );
        assert_ne!(
            target_icon(CargoTargetKind::Bin),
            target_icon(CargoTargetKind::Lib)
        );
    }

    #[test]
    fn resolves_manifest_of_chosen_path() {
        assert_eq!(
            manifest_for_chosen_path(Path::new("/w/Cargo.toml")),
            PathBuf::from("/w/Cargo.toml")
        );
        assert_eq!(
            manifest_for_chosen_path(Path::new("/w/member")),
            PathBuf::from("/w/member/Cargo.toml")
        );
    }
}
