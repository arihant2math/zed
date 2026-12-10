//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/workspace/FeatureGraph.kt

use rover_base::graph::PresentableGraph;
use rover_base::openapiext::test_assert_with_lazy_message;
use rustc_hash::FxHashMap;

use super::{FeatureName, FeatureState, PackageFeature, PackageRoot};

/// Dependencies between Cargo features: an edge goes from a feature to every feature that
/// enables it.
#[derive(Debug, Clone, Default)]
pub struct FeatureGraph {
    graph: PresentableGraph<PackageFeature, ()>,
    feature_to_node: FxHashMap<PackageFeature, usize>,
}

impl FeatureGraph {
    pub fn empty() -> FeatureGraph {
        FeatureGraph::default()
    }

    /// Builds a graph from features mapped to the features they enable.
    pub fn build_for(features: &FxHashMap<PackageFeature, Vec<PackageFeature>>) -> FeatureGraph {
        let mut graph = PresentableGraph::new();
        let mut feature_to_node = FxHashMap::default();

        for feature in features.keys() {
            feature_to_node
                .entry(feature.clone())
                .or_insert_with(|| graph.add_node(feature.clone()));
        }

        for (feature, dependencies) in features {
            let target_node = feature_to_node[feature];
            for dependency in dependencies {
                let Some(&source_node) = feature_to_node.get(dependency) else {
                    test_assert_with_lazy_message(
                        || false,
                        || format!("Unknown feature {dependency} (dependency of {feature})"),
                    );
                    continue;
                };
                graph.add_edge(source_node, target_node, ());
            }
        }

        FeatureGraph {
            graph,
            feature_to_node,
        }
    }

    /// Applies `f` to a fresh [`FeaturesView`] with every feature in `default_state` and
    /// returns the resulting state.
    pub fn apply(
        &self,
        default_state: FeatureState,
        f: impl FnOnce(&mut FeaturesView<'_>),
    ) -> FxHashMap<PackageFeature, FeatureState> {
        let mut view = FeaturesView::new(self, default_state);
        f(&mut view);
        view.state
    }

    /// Like [`FeatureGraph::apply`], but starts from `state`; features missing in `state` are
    /// disabled.
    pub fn apply_to(
        &self,
        state: &FxHashMap<PackageFeature, FeatureState>,
        f: impl FnOnce(&mut FeaturesView<'_>),
    ) -> FxHashMap<PackageFeature, FeatureState> {
        let mut view = FeaturesView::new(self, FeatureState::Disabled);
        for (feature, current) in &mut view.state {
            if let Some(&known) = state.get(feature) {
                *current = known;
            }
        }
        f(&mut view);
        view.state
    }
}

/// A mutable view of a [`FeatureGraph`].
pub struct FeaturesView<'a> {
    graph: &'a FeatureGraph,
    pub state: FxHashMap<PackageFeature, FeatureState>,
}

impl<'a> FeaturesView<'a> {
    fn new(graph: &'a FeatureGraph, default_state: FeatureState) -> FeaturesView<'a> {
        let state = graph
            .feature_to_node
            .keys()
            .map(|feature| (feature.clone(), default_state))
            .collect();
        FeaturesView { graph, state }
    }

    pub fn enable_all<'f>(&mut self, features: impl IntoIterator<Item = &'f PackageFeature>) {
        for feature in features {
            self.enable(feature);
        }
    }

    pub fn disable_all<'f>(&mut self, features: impl IntoIterator<Item = &'f PackageFeature>) {
        for feature in features {
            self.disable(feature);
        }
    }

    /// Enables `feature` together with every feature it depends on.
    pub fn enable(&mut self, feature: &PackageFeature) {
        if let Some(&node) = self.graph.feature_to_node.get(feature) {
            self.set_transitively(node, FeatureState::Enabled);
        }
    }

    /// Disables `feature` together with every feature that depends on it.
    pub fn disable(&mut self, feature: &PackageFeature) {
        if let Some(&node) = self.graph.feature_to_node.get(feature) {
            self.set_transitively(node, FeatureState::Disabled);
        }
    }

    fn set_transitively(&mut self, node: usize, new_state: FeatureState) {
        let graph = &self.graph.graph;
        let mut stack = vec![node];
        while let Some(node) = stack.pop() {
            let feature = &graph.get_node(node).data;
            if self.state.get(feature) == Some(&new_state) {
                continue;
            }
            self.state.insert(feature.clone(), new_state);
            match new_state {
                FeatureState::Enabled => {
                    stack.extend(graph.incoming_edges(node).map(|edge| edge.source))
                }
                FeatureState::Disabled => {
                    stack.extend(graph.outgoing_edges(node).map(|edge| edge.target))
                }
            }
        }
    }
}

pub trait FeatureGraphExt {
    fn associate_by_package_root(
        &self,
    ) -> FxHashMap<PackageRoot, FxHashMap<FeatureName, FeatureState>>;
}

impl FeatureGraphExt for FxHashMap<PackageFeature, FeatureState> {
    fn associate_by_package_root(
        &self,
    ) -> FxHashMap<PackageRoot, FxHashMap<FeatureName, FeatureState>> {
        let mut map: FxHashMap<PackageRoot, FxHashMap<FeatureName, FeatureState>> =
            FxHashMap::default();
        for (feature, &state) in self {
            map.entry(feature.pkg.root_directory())
                .or_default()
                .insert(feature.name.clone(), state);
        }
        map
    }
}

#[cfg(test)]
mod tests {
    use camino::Utf8PathBuf;

    use super::*;
    use crate::cargo::{CargoConfig, CfgOptions};
    use crate::project::workspace::cargo_workspace::tests::{lib, package};
    use crate::project::workspace::{
        CargoWorkspace, CargoWorkspaceData, FeatureGraphExt, Package, PackageOrigin,
    };

    fn packages() -> (Package, Package) {
        let data = CargoWorkspaceData {
            packages: vec![
                package("a", PackageOrigin::Workspace, vec![lib("a", "a")], &[]),
                package("b", PackageOrigin::Dependency, vec![lib("b", "b")], &[]),
            ],
            ..CargoWorkspaceData::default()
        };
        let workspace = CargoWorkspace::deserialize(
            Utf8PathBuf::from("/a/Cargo.toml"),
            &data,
            CfgOptions::empty(),
            CargoConfig::default(),
        );
        let mut packages = workspace.packages();
        (packages.next().unwrap(), packages.next().unwrap())
    }

    /// `a/default -> [a/foo, b/bar]`, `a/foo -> [a/baz]`, `b/bar -> []`, `a/baz -> []`
    fn graph(a: &Package, b: &Package) -> (FeatureGraph, [PackageFeature; 4]) {
        let default = PackageFeature::new(a.clone(), "default");
        let foo = PackageFeature::new(a.clone(), "foo");
        let baz = PackageFeature::new(a.clone(), "baz");
        let bar = PackageFeature::new(b.clone(), "bar");
        let features = FxHashMap::from_iter([
            (default.clone(), vec![foo.clone(), bar.clone()]),
            (foo.clone(), vec![baz.clone()]),
            (bar.clone(), vec![]),
            (baz.clone(), vec![]),
        ]);
        (FeatureGraph::build_for(&features), [default, foo, baz, bar])
    }

    #[test]
    fn enable_transitively() {
        let (a, b) = packages();
        let (graph, [default, foo, baz, bar]) = graph(&a, &b);
        let state = graph.apply(FeatureState::Disabled, |view| view.enable(&foo));
        assert_eq!(state[&foo], FeatureState::Enabled);
        assert_eq!(state[&baz], FeatureState::Enabled);
        assert_eq!(state[&default], FeatureState::Disabled);
        assert_eq!(state[&bar], FeatureState::Disabled);

        let state = graph.apply(FeatureState::Disabled, |view| view.enable_all([&default]));
        assert!(state.values().all(|it| it.is_enabled()));
    }

    #[test]
    fn disable_transitively() {
        let (a, b) = packages();
        let (graph, [default, foo, baz, bar]) = graph(&a, &b);
        let state = graph.apply(FeatureState::Enabled, |view| view.disable(&baz));
        assert_eq!(state[&baz], FeatureState::Disabled);
        assert_eq!(state[&foo], FeatureState::Disabled);
        assert_eq!(state[&default], FeatureState::Disabled);
        assert_eq!(state[&bar], FeatureState::Enabled);

        let unknown = PackageFeature::new(b.clone(), "unknown");
        let state = graph.apply(FeatureState::Enabled, |view| {
            view.disable_all([&unknown, &bar])
        });
        assert_eq!(state.len(), 4);
        assert_eq!(state[&bar], FeatureState::Disabled);
        assert_eq!(state[&default], FeatureState::Disabled);
        assert_eq!(state[&foo], FeatureState::Enabled);
        assert_eq!(!state[&foo], FeatureState::Disabled);
    }

    #[test]
    fn group_by_package_root() {
        let (a, b) = packages();
        let (graph, [default, ..]) = graph(&a, &b);
        let by_root = graph
            .apply(FeatureState::Disabled, |view| view.enable(&default))
            .associate_by_package_root();
        assert_eq!(by_root.len(), 2);
        assert_eq!(by_root[&a.root_directory()].len(), 3);
        assert_eq!(by_root[&b.root_directory()]["bar"], FeatureState::Enabled);
        assert!(
            FeatureGraph::empty()
                .apply(FeatureState::Enabled, |_| {})
                .is_empty()
        );
        assert_eq!(default.to_string(), "a/default");
    }
}
