//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/toolwindow/CargoProjectTreeStructure.kt
//!
//! The Cargo tree shown by the panel and the presentation of its nodes.

use std::path::{Path, PathBuf};

use collections::HashSet;
use ui::prelude::*;

use super::MANIFEST_FILE;
use crate::protocol::{
    CargoFeature, CargoModifyFeaturesParams, CargoPackage, CargoProject, CargoProjectStatus,
    CargoProjectStatusKind, CargoRunTargetParams, CargoTarget, CargoTargetKind, FeatureState,
};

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

pub(super) fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The manifest to attach for a path chosen in the file picker: the path itself when it is a
/// `Cargo.toml`, otherwise the `Cargo.toml` of the chosen directory.
pub(super) fn manifest_for_chosen_path(path: &Path) -> PathBuf {
    if path.file_name().is_some_and(|name| name == MANIFEST_FILE) {
        path.to_path_buf()
    } else {
        path.join(MANIFEST_FILE)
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
