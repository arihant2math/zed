//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/workspace/CargoWorkspace.kt

use std::borrow::Cow;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, LazyLock};

use camino::{Utf8Path, Utf8PathBuf};
use indexmap::IndexMap;
use rover_base::vfs::{Vfs, VfsPath};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::cargo::{CargoConfig, CfgOptions};
use crate::toolchain::impl_::RustcVersion;

use super::standard_library::{CORE, STD};
use super::{
    CargoWorkspaceData, CargoWorkspaceDataDependency, CargoWorkspaceDataPackage,
    CargoWorkspaceDataTarget, FeatureActivation, FeatureDep, FeatureGraph, FeatureGraphExt,
    FeatureName, FeatureSource, FeatureState, PackageFeature, PackageId, PackageOrigin,
    PackageRoot, ProcMacroArtifact, StandardLibrary,
};

/// Rust project model represented roughly in the same way as in Cargo itself.
///
/// The workspace owns all its packages, targets and dependencies; [`Package`], [`Target`] and
/// [`Dependency`] are cheap handles into it. Handles compare by identity: two handles are
/// equal only if they point to the same item of the same workspace instance.
#[derive(Clone)]
pub struct CargoWorkspace(Arc<WorkspaceImpl>);

struct WorkspaceImpl {
    manifest_path: Utf8PathBuf,
    workspace_root_url: Option<String>,
    cfg_options: CfgOptions,
    cargo_config: CargoConfig,
    features_state: WorkspaceFeatures,
    packages: Vec<PackageImpl>,
    target_by_crate_root_url: FxHashMap<String, (usize, usize)>,
}

#[derive(Clone, Default)]
struct WorkspaceFeatures {
    activation: FeatureActivation,
    state: FxHashMap<PackageRoot, FxHashMap<FeatureName, FeatureState>>,
    source: FxHashMap<PackageRoot, FxHashMap<FeatureName, FeatureSource>>,
}

struct InferredFeatures {
    state: FxHashMap<PackageFeature, FeatureState>,
    source: FxHashMap<PackageFeature, FeatureSource>,
}

const DEFAULT_FEATURE: &str = "default";

fn is_controlled_by_user(origin: PackageOrigin) -> bool {
    matches!(origin, PackageOrigin::Workspace | PackageOrigin::Stdlib)
}

struct PackageImpl {
    id: PackageId,
    // In tests the in-memory file system is used, so this can't be a path.
    content_root_url: String,
    name: String,
    version: String,
    targets: Vec<TargetImpl>,
    source: Option<String>,
    origin: PackageOrigin,
    edition: Edition,
    cfg_options: Option<CfgOptions>,
    /// See [`crate::toolchain::impl_::CargoMetadataPackage::features`].
    raw_features: IndexMap<FeatureName, Vec<FeatureDep>>,
    cargo_enabled_features: FxHashSet<FeatureName>,
    env: FxHashMap<String, String>,
    out_dir_url: Option<String>,
    proc_macro_artifact: Option<ProcMacroArtifact>,
    dependencies: Vec<DependencyImpl>,
}

struct TargetImpl {
    crate_root_url: String,
    name: String,
    kind: TargetKind,
    edition: Edition,
    doctest: bool,
    required_features: Vec<FeatureName>,
    cfg_options: CfgOptions,
}

#[derive(Clone)]
struct DependencyImpl {
    pkg: usize,
    name: String,
    dep_kinds: Vec<DepKindInfo>,
    is_optional: bool,
    are_default_features_enabled: bool,
    required_features: FxHashSet<String>,
    cargo_feature_dependency_package_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DepKindInfo {
    pub kind: DepKind,
    pub target: Option<String>,
}

impl DepKindInfo {
    pub fn new(kind: DepKind) -> DepKindInfo {
        DepKindInfo { kind, target: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DepKind {
    /// Cargo versions prior to `1.41.0` don't classify dependencies.
    Unclassified,
    Stdlib,
    /// `[dependencies]`
    Normal,
    /// `[dev-dependencies]`
    Development,
    /// `[build-dependencies]`
    Build,
}

impl DepKind {
    pub fn cargo_name(self) -> Option<&'static str> {
        match self {
            DepKind::Unclassified | DepKind::Normal => None,
            DepKind::Stdlib => Some("stdlib?"),
            DepKind::Development => Some("dev"),
            DepKind::Build => Some("build"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TargetKind {
    Lib(LibKinds),
    Bin,
    Test,
    ExampleBin,
    ExampleLib(LibKinds),
    Bench,
    CustomBuild,
    Unknown,
}

impl TargetKind {
    pub fn name(&self) -> &'static str {
        match self {
            TargetKind::Lib(_) => "lib",
            TargetKind::Bin => "bin",
            TargetKind::Test => "test",
            TargetKind::ExampleBin | TargetKind::ExampleLib(_) => "example",
            TargetKind::Bench => "bench",
            TargetKind::CustomBuild => "custom-build",
            TargetKind::Unknown => "unknown",
        }
    }

    pub fn is_lib(&self) -> bool {
        matches!(self, TargetKind::Lib(_))
    }

    pub fn is_bin(&self) -> bool {
        matches!(self, TargetKind::Bin)
    }

    pub fn is_example_bin(&self) -> bool {
        matches!(self, TargetKind::ExampleBin)
    }

    pub fn is_custom_build(&self) -> bool {
        matches!(self, TargetKind::CustomBuild)
    }

    pub fn is_proc_macro(&self) -> bool {
        matches!(self, TargetKind::Lib(kinds) if kinds.contains(LibKind::ProcMacro))
    }

    pub fn can_have_main_function(&self) -> bool {
        self.is_bin() || self.is_example_bin() || self.is_custom_build()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LibKind {
    Lib,
    Dylib,
    Staticlib,
    Cdylib,
    Rlib,
    ProcMacro,
    Unknown,
}

impl LibKind {
    const ALL: [LibKind; 7] = [
        LibKind::Lib,
        LibKind::Dylib,
        LibKind::Staticlib,
        LibKind::Cdylib,
        LibKind::Rlib,
        LibKind::ProcMacro,
        LibKind::Unknown,
    ];

    fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// A set of [`LibKind`]s.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct LibKinds(u8);

impl LibKinds {
    pub fn of(kinds: &[LibKind]) -> LibKinds {
        kinds.iter().copied().collect()
    }

    pub fn contains(self, kind: LibKind) -> bool {
        self.0 & kind.bit() != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn iter(self) -> impl Iterator<Item = LibKind> {
        LibKind::ALL
            .into_iter()
            .filter(move |&kind| self.contains(kind))
    }
}

impl FromIterator<LibKind> for LibKinds {
    fn from_iter<I: IntoIterator<Item = LibKind>>(kinds: I) -> LibKinds {
        LibKinds(kinds.into_iter().fold(0, |bits, kind| bits | kind.bit()))
    }
}

impl fmt::Debug for LibKinds {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.iter()).finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Edition {
    Edition2015,
    #[default]
    Edition2018,
    Edition2021,
    Edition2024,
}

impl Edition {
    pub const ALL: [Edition; 4] = [
        Edition::Edition2015,
        Edition::Edition2018,
        Edition::Edition2021,
        Edition::Edition2024,
    ];

    pub const LATEST: Edition = Edition::Edition2024;

    pub fn presentation(self) -> &'static str {
        match self {
            Edition::Edition2015 => "2015",
            Edition::Edition2018 => "2018",
            Edition::Edition2021 => "2021",
            Edition::Edition2024 => "2024",
        }
    }

    /// The edition named `presentation`, e.g. `"2021"`. A year after the latest known edition
    /// counts as the latest edition, so that a newer toolchain keeps the most recent semantics.
    pub fn from_presentation(presentation: &str) -> Option<Edition> {
        if let Some(edition) = Edition::ALL
            .into_iter()
            .find(|it| it.presentation() == presentation)
        {
            return Some(edition);
        }
        let year = presentation.parse::<u32>().ok()?;
        let latest_year = Edition::LATEST.presentation().parse::<u32>().ok()?;
        (year > latest_year).then_some(Edition::LATEST)
    }
}

impl CargoWorkspace {
    /// Builds a workspace from `data`.
    ///
    /// Packages form mostly a DAG: a dev-dependency `X` of package `P` can depend on `P`
    /// itself. That is fine for Cargo, which compiles `P` without `X`, then `X`, then the tests
    /// of `P`, so cycles are allowed here.
    pub fn deserialize(
        manifest_path: Utf8PathBuf,
        data: &CargoWorkspaceData,
        cfg_options: CfgOptions,
        cargo_config: CargoConfig,
    ) -> CargoWorkspace {
        let mut result = WorkspaceImpl::new(
            manifest_path,
            data.workspace_root_url.clone(),
            data.packages.clone(),
            cfg_options,
            cargo_config,
            WorkspaceFeatures::default(),
        );
        let id_to_package = result.id_to_package();
        for &index in id_to_package.values() {
            result.add_dependencies(index, data, &id_to_package);
        }
        CargoWorkspace(Arc::new(result))
    }

    pub fn manifest_path(&self) -> &Utf8Path {
        &self.0.manifest_path
    }

    pub fn content_root(&self) -> &Utf8Path {
        let manifest_path = self.manifest_path();
        manifest_path.parent().unwrap_or(manifest_path)
    }

    pub fn workspace_root_url(&self) -> Option<&str> {
        self.0.workspace_root_url.as_deref()
    }

    pub fn workspace_root(&self) -> Option<VfsPath> {
        self.workspace_root_url().map(VfsPath::parse)
    }

    pub fn cfg_options(&self) -> &CfgOptions {
        &self.0.cfg_options
    }

    pub fn cargo_config(&self) -> &CargoConfig {
        &self.0.cargo_config
    }

    /// The flat list of packages including workspace members, dependencies, transitive
    /// dependencies and stdlib. Filter by [`PackageOrigin::Workspace`] to get the members.
    pub fn packages(&self) -> impl ExactSizeIterator<Item = Package> + '_ {
        (0..self.0.packages.len()).map(|index| self.package(index))
    }

    fn package(&self, index: usize) -> Package {
        Package {
            workspace: self.clone(),
            index,
        }
    }

    pub fn find_package_by_id(&self, id: &str) -> Option<Package> {
        self.packages().find(|pkg| pkg.id() == id)
    }

    /// Finds a package by its name or normalized name. `is_std` restricts the search to stdlib
    /// packages (`Some(true)`) or to workspace and dependency packages (`Some(false)`).
    pub fn find_package_by_name(&self, name: &str, is_std: Option<bool>) -> Option<Package> {
        self.packages().find(|pkg| {
            if pkg.name() != name && pkg.norm_name() != name {
                return false;
            }
            match is_std {
                Some(true) => pkg.origin() == PackageOrigin::Stdlib,
                Some(false) => matches!(
                    pkg.origin(),
                    PackageOrigin::Workspace | PackageOrigin::Dependency
                ),
                None => true,
            }
        })
    }

    pub fn find_target_by_crate_root(&self, root: &VfsPath) -> Option<Target> {
        let find = |url: &str| {
            let &(package, index) = self.0.target_by_crate_root_url.get(url)?;
            Some(Target {
                pkg: self.package(package),
                index,
            })
        };
        find(&root.url()).or_else(|| {
            let canonical = root.as_local()?.canonicalize_utf8().ok()?;
            find(&VfsPath::new_local(canonical).url())
        })
    }

    pub fn is_crate_root(&self, root: &VfsPath) -> bool {
        self.find_target_by_crate_root(root).is_some()
    }

    pub fn has_standard_library(&self) -> bool {
        self.packages()
            .any(|pkg| pkg.origin() == PackageOrigin::Stdlib)
    }

    /// The graph of features of all packages. It is computed on every call since its nodes
    /// reference the workspace.
    pub fn feature_graph(&self) -> FeatureGraph {
        let mut wrapped_features: FxHashMap<PackageFeature, Vec<PackageFeature>> =
            FxHashMap::default();

        for pkg in self.packages() {
            let pkg_features = &pkg.data().raw_features;
            for (name, feature_deps) in pkg_features {
                let package_feature = PackageFeature::new(pkg.clone(), name.clone());
                if wrapped_features.contains_key(&package_feature) {
                    continue;
                }
                let wrapped_deps = feature_deps
                    .iter()
                    .flat_map(|feature_dep| wrap_feature_dep(&pkg, feature_dep))
                    .collect();
                wrapped_features.insert(package_feature, wrapped_deps);
            }
        }

        FeatureGraph::build_for(&wrapped_features)
    }

    pub fn with_stdlib(
        &self,
        stdlib: &StandardLibrary,
        cfg_options: CfgOptions,
        rustc_version: Option<&RustcVersion>,
    ) -> CargoWorkspace {
        // Workspace packages and targets have backlinks, so the whole workspace is rebuilt
        // from scratch instead of just adding in the stdlib.
        let (new_packages_data, stdlib) = if !stdlib.is_part_of_cargo_project {
            let mut packages_data = self.packages_data();
            packages_data.extend(stdlib.as_package_data(rustc_version));
            (packages_data, Cow::Borrowed(stdlib))
        } else {
            // In the case of https://github.com/rust-lang/rust project, stdlib is already a
            // part of the project, so no need to add extra packages.
            let std_crate_package_roots: FxHashSet<&str> = stdlib
                .crates()
                .iter()
                .map(|it| it.content_root_url.as_str())
                .collect();
            let (std_packages_data, other_packages_data): (Vec<_>, Vec<_>) = self
                .packages_data()
                .into_iter()
                .partition(|it| std_crate_package_roots.contains(it.content_root_url.as_str()));
            let std_packages_by_package_root: FxHashMap<&str, &CargoWorkspaceDataPackage> =
                std_packages_data
                    .iter()
                    .map(|it| (it.content_root_url.as_str(), it))
                    .collect();
            let pkg_id_mapping: FxHashMap<&str, PackageId> = stdlib
                .crates()
                .iter()
                .map(|it| {
                    let new_id = std_packages_by_package_root
                        .get(it.content_root_url.as_str())
                        .map_or_else(|| it.id.clone(), |pkg| pkg.id.clone());
                    (it.id.as_str(), new_id)
                })
                .collect();
            let map_id = |id: &PackageId| pkg_id_mapping.get(id.as_str()).unwrap_or(id).clone();

            let mut new_stdlib = stdlib.clone();
            new_stdlib.workspace_data.packages = stdlib
                .crates()
                .iter()
                .map(|it| CargoWorkspaceDataPackage {
                    id: map_id(&it.id),
                    ..it.clone()
                })
                .collect();
            new_stdlib.workspace_data.dependencies = stdlib
                .workspace_data
                .dependencies
                .iter()
                .map(|(old_id, dependencies)| {
                    let new_dependencies = dependencies
                        .iter()
                        .map(|it| CargoWorkspaceDataDependency {
                            id: map_id(&it.id),
                            ..it.clone()
                        })
                        .collect();
                    (map_id(old_id), new_dependencies)
                })
                .collect();

            let mut packages_data = other_packages_data;
            packages_data.extend(std_packages_data.into_iter().map(|it| {
                CargoWorkspaceDataPackage {
                    origin: PackageOrigin::Stdlib,
                    ..it
                }
            }));
            (packages_data, Cow::Owned(new_stdlib))
        };

        let std_all: FxHashSet<&str> = stdlib.crates().iter().map(|it| it.id.as_str()).collect();
        let std_internal_deps: FxHashSet<&str> = stdlib
            .crates()
            .iter()
            .filter(|it| it.origin == PackageOrigin::StdlibDependency)
            .map(|it| it.id.as_str())
            .collect();

        let mut result = WorkspaceImpl::new(
            self.0.manifest_path.clone(),
            self.0.workspace_root_url.clone(),
            new_packages_data,
            cfg_options,
            self.0.cargo_config.clone(),
            self.0.features_state.clone(),
        );

        let old_id_to_package = self.0.id_to_package();
        let new_id_to_package = result.id_to_package();
        let stdlib_dependencies: Vec<DependencyImpl> = (0..result.packages.len())
            .filter(|&index| {
                let pkg = &result.packages[index];
                pkg.origin == PackageOrigin::Stdlib && !std_internal_deps.contains(pkg.id.as_str())
            })
            .map(|index| result.dependency_to(index, vec![DepKindInfo::new(DepKind::Stdlib)]))
            .collect();

        // Bare-metal targets have only `core` and `alloc`; the packages compiled for them see
        // the rest of the stdlib only from their build scripts. Proc macros and build
        // dependencies are compiled for the host and keep the whole stdlib.
        let bare_metal_packages = if result
            .cfg_options
            .is_name_value_enabled("target_os", "none")
        {
            self.0.target_compiled_packages()
        } else {
            FxHashSet::default()
        };
        let bare_metal_stdlib_dependencies: Vec<DependencyImpl> = stdlib_dependencies
            .iter()
            .map(|dependency| {
                if is_bare_metal_stdlib_crate(&dependency.name) {
                    dependency.clone()
                } else {
                    DependencyImpl {
                        dep_kinds: vec![DepKindInfo::new(DepKind::Build)],
                        ..dependency.clone()
                    }
                }
            })
            .collect();

        for (id, &index) in &new_id_to_package {
            if std_all.contains(id.as_str()) {
                // `pkg` is a crate from stdlib
                result.add_dependencies(index, &stdlib.workspace_data, &new_id_to_package);
                continue;
            }
            let inherited = self
                .0
                .dependencies_remapped(old_id_to_package.get(id).copied(), &new_id_to_package);
            let pkg = &mut result.packages[index];
            pkg.dependencies.extend(inherited);
            let explicit_deps: FxHashSet<String> =
                pkg.dependencies.iter().map(|it| it.name.clone()).collect();
            let stdlib_dependencies = if bare_metal_packages.contains(id) {
                &bare_metal_stdlib_dependencies
            } else {
                &stdlib_dependencies
            };
            pkg.dependencies.extend(
                stdlib_dependencies
                    .iter()
                    .filter(|it| !explicit_deps.contains(&it.name))
                    .cloned(),
            );
        }

        CargoWorkspace(Arc::new(result))
    }

    /// The features of workspace packages that are enabled unless the user overrides them.
    pub fn feature_activation(&self) -> FeatureActivation {
        self.0.features_state.activation
    }

    /// Sets the [`FeatureActivation`] used the next time the feature state is recomputed, e.g.
    /// by [`CargoWorkspace::with_feature_overrides`].
    pub fn with_feature_activation(&self, activation: FeatureActivation) -> CargoWorkspace {
        let mut features = self.0.features_state.clone();
        features.activation = activation;
        let result = WorkspaceImpl::new(
            self.0.manifest_path.clone(),
            self.0.workspace_root_url.clone(),
            self.packages_data(),
            self.0.cfg_options.clone(),
            self.0.cargo_config.clone(),
            features,
        )
        .with_dependencies_of(&self.0);
        CargoWorkspace(Arc::new(result))
    }

    /// Recomputes the state of every feature, disabling the features listed in
    /// `user_disabled_features` (package roots mapped to feature names).
    pub fn with_disabled_features(
        &self,
        user_disabled_features: &FxHashMap<PackageRoot, FxHashSet<FeatureName>>,
    ) -> CargoWorkspace {
        self.with_feature_overrides(&FxHashMap::default(), user_disabled_features)
    }

    /// Recomputes the state of every feature, enabling the features listed in
    /// `user_enabled_features` and disabling the features listed in `user_disabled_features`
    /// (package roots mapped to feature names). Disabling wins.
    pub fn with_feature_overrides(
        &self,
        user_enabled_features: &FxHashMap<PackageRoot, FxHashSet<FeatureName>>,
        user_disabled_features: &FxHashMap<PackageRoot, FxHashSet<FeatureName>>,
    ) -> CargoWorkspace {
        let inferred = self.infer_feature_state(user_enabled_features, user_disabled_features);
        let mut source: FxHashMap<PackageRoot, FxHashMap<FeatureName, FeatureSource>> =
            FxHashMap::default();
        for (feature, feature_source) in inferred.source {
            source
                .entry(feature.pkg.root_directory())
                .or_default()
                .insert(feature.name, feature_source);
        }
        let features = WorkspaceFeatures {
            activation: self.0.features_state.activation,
            state: inferred.state.associate_by_package_root(),
            source,
        };

        let result = WorkspaceImpl::new(
            self.0.manifest_path.clone(),
            self.0.workspace_root_url.clone(),
            self.packages_data(),
            self.0.cfg_options.clone(),
            self.0.cargo_config.clone(),
            features,
        )
        .with_dependencies_of(&self.0);
        CargoWorkspace(Arc::new(result))
    }

    /// The state of every feature without user overrides.
    pub fn baseline_feature_state(&self) -> FxHashMap<PackageFeature, FeatureState> {
        let empty = FxHashMap::default();
        self.infer_feature_state(&empty, &empty).state
    }

    /// The current state of every feature of every package.
    pub fn current_feature_state(&self) -> FxHashMap<PackageFeature, FeatureState> {
        self.packages()
            .flat_map(|pkg| {
                pkg.feature_state()
                    .iter()
                    .map(|(name, &state)| (PackageFeature::new(pkg.clone(), name.clone()), state))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Infers the state of each Cargo feature of each package in the workspace (including
    /// dependencies).
    ///
    /// The features of user-controlled packages ([`PackageOrigin::Workspace`] and
    /// [`PackageOrigin::Stdlib`]) are enabled according to [`FeatureActivation`] (stdlib
    /// packages always have all features enabled) and the user overrides. Then dependency
    /// features are enabled transitively based on that state, feature dependencies and the
    /// features requested by dependency declarations.
    fn infer_feature_state(
        &self,
        user_enabled_features: &FxHashMap<PackageRoot, FxHashSet<FeatureName>>,
        user_disabled_features: &FxHashMap<PackageRoot, FxHashSet<FeatureName>>,
    ) -> InferredFeatures {
        let feature_graph = self.feature_graph();
        let activation = self.0.features_state.activation;
        let user_features = |overrides: &FxHashMap<PackageRoot, FxHashSet<FeatureName>>| {
            self.packages()
                .filter(|pkg| is_controlled_by_user(pkg.origin()))
                .flat_map(|pkg| {
                    overrides
                        .get(&pkg.root_directory())
                        .into_iter()
                        .flatten()
                        .filter(|name| pkg.data().raw_features.contains_key(*name))
                        .map(|name| PackageFeature::new(pkg.clone(), name.clone()))
                        .collect::<Vec<_>>()
                })
                .collect::<FxHashSet<PackageFeature>>()
        };
        let enabled_by_user = user_features(user_enabled_features);
        let disabled_by_user = user_features(user_disabled_features);

        let mut default_features: FxHashSet<PackageFeature> = FxHashSet::default();
        // Features requested by dependency declarations:
        //
        // ```toml
        // [dependencies]
        // foo = { version = "*", features = ["bar", "baz"] }
        // ```
        let mut requested_features: FxHashSet<PackageFeature> = FxHashSet::default();
        for pkg in self.packages() {
            let all_enabled = match pkg.origin() {
                PackageOrigin::Stdlib => true,
                PackageOrigin::Workspace => activation == FeatureActivation::All,
                PackageOrigin::StdlibDependency | PackageOrigin::Dependency => false,
            };
            if all_enabled {
                default_features.extend(pkg.features());
            } else if pkg.origin() == PackageOrigin::Workspace
                && pkg.data().raw_features.contains_key(DEFAULT_FEATURE)
            {
                default_features.insert(PackageFeature::new(pkg.clone(), DEFAULT_FEATURE));
            }

            for dependency in pkg.dependencies() {
                let dependency_pkg = dependency.pkg();
                let raw_features = &dependency_pkg.data().raw_features;
                let default = dependency
                    .are_default_features_enabled()
                    .then_some(DEFAULT_FEATURE);
                for name in default
                    .into_iter()
                    .chain(dependency.required_features().iter().map(String::as_str))
                {
                    if raw_features.contains_key(name) {
                        requested_features
                            .insert(PackageFeature::new(dependency_pkg.clone(), name));
                    }
                }
            }
        }
        // The features of workspace members are controlled by the user, so the features
        // requested by other packages are only a part of the initial state, which the user can
        // override. Stdlib packages have all features enabled anyway.
        let (requested_by_workspace, requested_by_dependencies): (Vec<_>, Vec<_>) =
            requested_features
                .iter()
                .filter(|it| it.pkg.origin() != PackageOrigin::Stdlib)
                .partition(|it| it.pkg.origin() == PackageOrigin::Workspace);

        let user_controlled_state = feature_graph.apply(FeatureState::Disabled, |view| {
            view.enable_all(&default_features);
            if activation == FeatureActivation::CargoDefault {
                view.enable_all(requested_by_workspace.iter().copied());
            }
            view.enable_all(&enabled_by_user);
            view.disable_all(&disabled_by_user);
        });

        let state = feature_graph.apply(FeatureState::Disabled, |view| {
            for pkg in self.packages() {
                if !is_controlled_by_user(pkg.origin()) {
                    continue;
                }
                for feature in pkg.features() {
                    if user_controlled_state.get(&feature) == Some(&FeatureState::Enabled) {
                        view.enable(&feature);
                    }
                }
            }
            view.enable_all(requested_by_dependencies.iter().copied());
        });

        let source = state
            .iter()
            .filter_map(|(feature, &feature_state)| {
                let source = match feature_state {
                    _ if enabled_by_user.contains(feature)
                        || disabled_by_user.contains(feature) =>
                    {
                        FeatureSource::User
                    }
                    FeatureState::Disabled => return None,
                    FeatureState::Enabled if default_features.contains(feature) => {
                        FeatureSource::Default
                    }
                    FeatureState::Enabled if requested_features.contains(feature) => {
                        FeatureSource::Dependency
                    }
                    FeatureState::Enabled => FeatureSource::Implied,
                };
                Some((feature.clone(), source))
            })
            .collect();
        InferredFeatures { state, source }
    }

    pub fn with_implicit_dependency(
        &self,
        pkg_to_add: CargoWorkspaceDataPackage,
    ) -> CargoWorkspace {
        let pkg_to_add_id = pkg_to_add.id.clone();
        let mut new_packages_data = self.packages_data();
        new_packages_data.push(pkg_to_add);

        let mut result = WorkspaceImpl::new(
            self.0.manifest_path.clone(),
            self.0.workspace_root_url.clone(),
            new_packages_data,
            self.0.cfg_options.clone(),
            self.0.cargo_config.clone(),
            self.0.features_state.clone(),
        );

        let old_id_to_package = self.0.id_to_package();
        let new_id_to_package = result.id_to_package();
        let stdlib_dependencies: Vec<DependencyImpl> = (0..result.packages.len())
            .filter(|&index| result.packages[index].origin == PackageOrigin::Stdlib)
            .map(|index| result.dependency_to(index, vec![DepKindInfo::new(DepKind::Stdlib)]))
            .collect();
        let pkg_to_add_index = new_id_to_package[&pkg_to_add_id];
        let pkg_to_add_dependency =
            result.dependency_to(pkg_to_add_index, vec![DepKindInfo::new(DepKind::Stdlib)]);

        for (id, &index) in &new_id_to_package {
            if *id == pkg_to_add_id {
                result.packages[index]
                    .dependencies
                    .extend(stdlib_dependencies.iter().cloned());
                continue;
            }
            let inherited = self
                .0
                .dependencies_remapped(old_id_to_package.get(id).copied(), &new_id_to_package);
            let pkg = &mut result.packages[index];
            pkg.dependencies.extend(inherited);
            if !matches!(
                pkg.origin,
                PackageOrigin::Stdlib | PackageOrigin::StdlibDependency
            ) {
                pkg.dependencies.push(pkg_to_add_dependency.clone());
            }
        }

        CargoWorkspace(Arc::new(result))
    }

    /// Sets the edition of all non-stdlib packages and their targets.
    pub fn with_edition(&self, edition: Edition) -> CargoWorkspace {
        let packages_data = self
            .0
            .packages
            .iter()
            .map(|pkg| {
                let package_edition = match pkg.origin {
                    PackageOrigin::Stdlib | PackageOrigin::StdlibDependency => pkg.edition,
                    PackageOrigin::Workspace | PackageOrigin::Dependency => edition,
                };
                pkg.as_package_data(Some(package_edition))
            })
            .collect();
        let result = WorkspaceImpl::new(
            self.0.manifest_path.clone(),
            self.0.workspace_root_url.clone(),
            packages_data,
            self.0.cfg_options.clone(),
            self.0.cargo_config.clone(),
            self.0.features_state.clone(),
        )
        .with_dependencies_of(&self.0);
        CargoWorkspace(Arc::new(result))
    }

    pub fn with_cfg_options(&self, cfg_options: CfgOptions) -> CargoWorkspace {
        let result = WorkspaceImpl::new(
            self.0.manifest_path.clone(),
            self.0.workspace_root_url.clone(),
            self.packages_data(),
            cfg_options,
            self.0.cargo_config.clone(),
            self.0.features_state.clone(),
        )
        .with_dependencies_of(&self.0);
        CargoWorkspace(Arc::new(result))
    }

    /// Replaces the features of all packages with `features` (features mapped to their
    /// dependencies) and enables all of them, see [`FeatureActivation::All`].
    pub fn with_cargo_features(
        &self,
        features: impl IntoIterator<Item = (PackageFeature, Vec<FeatureDep>)>,
    ) -> CargoWorkspace {
        let mut package_to_features: FxHashMap<usize, IndexMap<FeatureName, Vec<FeatureDep>>> =
            FxHashMap::default();
        for (feature, deps) in features {
            if feature.pkg.workspace == *self {
                package_to_features
                    .entry(feature.pkg.index)
                    .or_default()
                    .insert(feature.name, deps);
            }
        }
        let packages_data = self
            .0
            .packages
            .iter()
            .enumerate()
            .map(|(index, pkg)| {
                let features = package_to_features.remove(&index).unwrap_or_default();
                CargoWorkspaceDataPackage {
                    enabled_features: features.keys().cloned().collect(),
                    features,
                    ..pkg.as_package_data(None)
                }
            })
            .collect();
        let result = WorkspaceImpl::new(
            self.0.manifest_path.clone(),
            self.0.workspace_root_url.clone(),
            packages_data,
            self.0.cfg_options.clone(),
            self.0.cargo_config.clone(),
            WorkspaceFeatures {
                activation: FeatureActivation::All,
                ..WorkspaceFeatures::default()
            },
        )
        .with_dependencies_of(&self.0);
        CargoWorkspace(Arc::new(result)).with_disabled_features(&FxHashMap::default())
    }

    fn packages_data(&self) -> Vec<CargoWorkspaceDataPackage> {
        self.0
            .packages
            .iter()
            .map(|pkg| pkg.as_package_data(None))
            .collect()
    }
}

/// Maps an entry of a feature's dependency list to the features it enables.
fn wrap_feature_dep(pkg: &Package, feature_dep: &str) -> Vec<PackageFeature> {
    let pkg_features = &pkg.data().raw_features;
    if feature_dep.starts_with("dep:") {
        return Vec::new();
    }
    if pkg_features.contains_key(feature_dep) {
        return vec![PackageFeature::new(pkg.clone(), feature_dep)];
    }
    let Some((first_segment, name)) = feature_dep.split_once('/') else {
        return Vec::new();
    };
    let optional = first_segment.ends_with('?');
    let dep_name = first_segment.strip_suffix('?').unwrap_or(first_segment);

    let Some(dep) = pkg
        .dependencies()
        .find(|dep| dep.cargo_feature_dependency_package_name() == dep_name)
    else {
        return Vec::new();
    };
    let dep_pkg = dep.pkg();
    if !dep_pkg.data().raw_features.contains_key(name) {
        return Vec::new();
    }
    if !optional && dep.is_optional() {
        vec![
            PackageFeature::new(pkg.clone(), dep.cargo_feature_dependency_package_name()),
            PackageFeature::new(dep_pkg, name),
        ]
    } else {
        vec![PackageFeature::new(dep_pkg, name)]
    }
}

impl WorkspaceImpl {
    fn new(
        manifest_path: Utf8PathBuf,
        workspace_root_url: Option<String>,
        packages_data: Vec<CargoWorkspaceDataPackage>,
        cfg_options: CfgOptions,
        cargo_config: CargoConfig,
        features_state: WorkspaceFeatures,
    ) -> WorkspaceImpl {
        let packages: Vec<PackageImpl> = packages_data
            .into_iter()
            .map(|pkg| PackageImpl::new(pkg, &cfg_options))
            .collect();
        let target_by_crate_root_url = packages
            .iter()
            .enumerate()
            .flat_map(|(package_index, pkg)| {
                pkg.targets.iter().enumerate().map(move |(index, target)| {
                    (target.crate_root_url.clone(), (package_index, index))
                })
            })
            .collect();
        WorkspaceImpl {
            manifest_path,
            workspace_root_url,
            cfg_options,
            cargo_config,
            features_state,
            packages,
            target_by_crate_root_url,
        }
    }

    /// Package ids mapped to package indices, in package order. If several packages share an
    /// id, the last one wins.
    fn id_to_package(&self) -> IndexMap<PackageId, usize> {
        self.packages
            .iter()
            .enumerate()
            .map(|(index, pkg)| (pkg.id.clone(), index))
            .collect()
    }

    /// A dependency on the package `pkg` under its library target name.
    fn dependency_to(&self, pkg: usize, dep_kinds: Vec<DepKindInfo>) -> DependencyImpl {
        let package = &self.packages[pkg];
        let lib_target_norm_name = package.lib_target().map(TargetImpl::norm_name);
        let name = lib_target_norm_name
            .clone()
            .unwrap_or_else(|| package.norm_name());
        let cargo_feature_dependency_package_name = if Some(&name) == lib_target_norm_name.as_ref()
        {
            package.name.clone()
        } else {
            name.clone()
        };
        DependencyImpl {
            pkg,
            name,
            dep_kinds,
            is_optional: false,
            are_default_features_enabled: true,
            required_features: FxHashSet::default(),
            cargo_feature_dependency_package_name,
        }
    }

    /// The dependencies of the package `old_package` of this workspace, retargeted to the
    /// packages with the same ids in `new_packages`.
    fn dependencies_remapped(
        &self,
        old_package: Option<usize>,
        new_id_to_package: &IndexMap<PackageId, usize>,
    ) -> Vec<DependencyImpl> {
        let Some(old_package) = old_package else {
            return Vec::new();
        };
        self.packages[old_package]
            .dependencies
            .iter()
            .filter_map(|dep| {
                let new_pkg = *new_id_to_package.get(&self.packages[dep.pkg].id)?;
                Some(DependencyImpl {
                    pkg: new_pkg,
                    ..dep.clone()
                })
            })
            .collect()
    }

    /// The packages compiled for the build target rather than for the host: the workspace
    /// members and their normal and dev dependencies, but not proc macros, build
    /// dependencies, or anything only they depend on.
    fn target_compiled_packages(&self) -> FxHashSet<PackageId> {
        let is_host =
            |pkg: &PackageImpl| pkg.lib_target().is_some_and(|it| it.kind.is_proc_macro());
        let mut stack: Vec<usize> = (0..self.packages.len())
            .filter(|&index| {
                let pkg = &self.packages[index];
                pkg.origin == PackageOrigin::Workspace && !is_host(pkg)
            })
            .collect();
        let mut visited: FxHashSet<usize> = stack.iter().copied().collect();
        while let Some(index) = stack.pop() {
            for dependency in &self.packages[index].dependencies {
                let for_target = dependency.dep_kinds.is_empty()
                    || dependency
                        .dep_kinds
                        .iter()
                        .any(|it| it.kind != DepKind::Build);
                if for_target
                    && !is_host(&self.packages[dependency.pkg])
                    && visited.insert(dependency.pkg)
                {
                    stack.push(dependency.pkg);
                }
            }
        }
        visited
            .into_iter()
            .map(|index| self.packages[index].id.clone())
            .collect()
    }

    fn with_dependencies_of(mut self, other: &WorkspaceImpl) -> WorkspaceImpl {
        let other_id_to_package = other.id_to_package();
        let this_id_to_package = self.id_to_package();
        for (id, &index) in &this_id_to_package {
            let inherited = other
                .dependencies_remapped(other_id_to_package.get(id).copied(), &this_id_to_package);
            self.packages[index].dependencies.extend(inherited);
        }
        self
    }

    fn add_dependencies(
        &mut self,
        index: usize,
        workspace_data: &CargoWorkspaceData,
        packages_map: &IndexMap<PackageId, usize>,
    ) {
        let pkg = &self.packages[index];
        let no_raw_deps = Vec::new();
        let pkg_raw_deps = workspace_data
            .raw_dependencies
            .get(&pkg.id)
            .unwrap_or(&no_raw_deps);
        let new_dependencies: Vec<DependencyImpl> = workspace_data
            .dependencies
            .get(&pkg.id)
            .into_iter()
            .flatten()
            .filter_map(|dep| {
                let dependency_index = *packages_map.get(&dep.id)?;
                let dependency_package = &self.packages[dependency_index];

                let dep_target_name = dependency_package
                    .lib_target()
                    .map_or_else(|| dependency_package.norm_name(), TargetImpl::norm_name);
                let dep_name = dep.name.clone().unwrap_or_else(|| dep_target_name.clone());
                let rename = (dep_name != dep_target_name).then_some(&dep_name);

                // There can be several matching raw dependencies because a dependency can be
                // listed in different sections, e.g. [dev-dependencies] and
                // [build-dependencies]
                let raw_deps: Vec<_> = pkg_raw_deps
                    .iter()
                    .filter(|raw_dep| {
                        raw_dep.name == dependency_package.name
                            && raw_dep
                                .rename
                                .as_ref()
                                .map(|it| it.replace('-', "_"))
                                .as_ref()
                                == rename
                            && dep.dep_kinds.iter().any(|it| {
                                it.kind == DepKind::Unclassified
                                    || it.target == raw_dep.target
                                        && it.kind.cargo_name() == raw_dep.kind.as_deref()
                            })
                    })
                    .collect();

                Some(DependencyImpl {
                    pkg: dependency_index,
                    name: dep_name,
                    dep_kinds: dep.dep_kinds.clone(),
                    is_optional: raw_deps.iter().any(|it| it.optional),
                    are_default_features_enabled: raw_deps
                        .iter()
                        .any(|it| it.uses_default_features),
                    required_features: raw_deps
                        .iter()
                        .flat_map(|it| it.features.iter().cloned())
                        .collect(),
                    cargo_feature_dependency_package_name: raw_deps
                        .first()
                        .and_then(|it| it.rename.clone())
                        .unwrap_or_else(|| dependency_package.name.clone()),
                })
            })
            .collect();
        self.packages[index].dependencies.extend(new_dependencies);
    }
}

impl PackageImpl {
    fn new(data: CargoWorkspaceDataPackage, workspace_cfg_options: &CfgOptions) -> PackageImpl {
        let targets = data
            .targets
            .into_iter()
            .map(|target| {
                // https://doc.rust-lang.org/reference/conditional-compilation.html#proc_macro
                let proc_macro_options = if target.kind.is_proc_macro() {
                    CfgOptions::new(
                        FxHashMap::default(),
                        FxHashSet::from_iter(["proc_macro".to_owned()]),
                    )
                } else {
                    CfgOptions::empty()
                };
                let cfg_options = workspace_cfg_options.clone()
                    + data.cfg_options.clone().unwrap_or_else(CfgOptions::empty)
                    + proc_macro_options;
                TargetImpl {
                    crate_root_url: target.crate_root_url,
                    name: target.name,
                    kind: target.kind,
                    edition: target.edition,
                    doctest: target.doctest,
                    required_features: target.required_features,
                    cfg_options,
                }
            })
            .collect();
        PackageImpl {
            id: data.id,
            content_root_url: data.content_root_url,
            name: data.name,
            version: data.version,
            targets,
            source: data.source,
            origin: data.origin,
            edition: data.edition,
            cfg_options: data.cfg_options,
            raw_features: data.features,
            cargo_enabled_features: data.enabled_features,
            env: data.env,
            out_dir_url: data.out_dir_url,
            proc_macro_artifact: data.proc_macro_artifact,
            dependencies: Vec::new(),
        }
    }

    fn norm_name(&self) -> String {
        self.name.replace('-', "_")
    }

    fn lib_target(&self) -> Option<&TargetImpl> {
        self.targets.iter().find(|it| it.kind.is_lib())
    }

    fn as_package_data(&self, edition: Option<Edition>) -> CargoWorkspaceDataPackage {
        CargoWorkspaceDataPackage {
            id: self.id.clone(),
            content_root_url: self.content_root_url.clone(),
            name: self.name.clone(),
            version: self.version.clone(),
            targets: self
                .targets
                .iter()
                .map(|it| CargoWorkspaceDataTarget {
                    crate_root_url: it.crate_root_url.clone(),
                    name: it.name.clone(),
                    kind: it.kind.clone(),
                    edition: edition.unwrap_or(it.edition),
                    doctest: it.doctest,
                    required_features: it.required_features.clone(),
                })
                .collect(),
            source: self.source.clone(),
            origin: self.origin,
            edition: edition.unwrap_or(self.edition),
            features: self.raw_features.clone(),
            enabled_features: self.cargo_enabled_features.clone(),
            cfg_options: self.cfg_options.clone(),
            env: self.env.clone(),
            out_dir_url: self.out_dir_url.clone(),
            proc_macro_artifact: self.proc_macro_artifact.clone(),
        }
    }
}

impl TargetImpl {
    // Target names must be valid Rust identifiers, so Cargo normalizes them by mapping `-`
    // to `_`.
    fn norm_name(&self) -> String {
        self.name.replace('-', "_")
    }
}

impl PartialEq for CargoWorkspace {
    fn eq(&self, other: &CargoWorkspace) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for CargoWorkspace {}

impl Hash for CargoWorkspace {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.0).hash(state);
    }
}

impl fmt::Debug for CargoWorkspace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Workspace(packages=[")?;
        for pkg in self.packages() {
            writeln!(f, "    {pkg:?},")?;
        }
        write!(f, "])")
    }
}

/// A package of a [`CargoWorkspace`].
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Package {
    workspace: CargoWorkspace,
    index: usize,
}

impl Package {
    fn data(&self) -> &PackageImpl {
        &self.workspace.0.packages[self.index]
    }

    pub fn workspace(&self) -> &CargoWorkspace {
        &self.workspace
    }

    pub fn id(&self) -> &str {
        &self.data().id
    }

    pub fn name(&self) -> &str {
        &self.data().name
    }

    pub fn norm_name(&self) -> String {
        self.data().norm_name()
    }

    pub fn version(&self) -> &str {
        &self.data().version
    }

    pub fn source(&self) -> Option<&str> {
        self.data().source.as_deref()
    }

    pub fn origin(&self) -> PackageOrigin {
        self.data().origin
    }

    pub fn edition(&self) -> Edition {
        self.data().edition
    }

    pub fn content_root_url(&self) -> &str {
        &self.data().content_root_url
    }

    pub fn content_root(&self) -> VfsPath {
        VfsPath::parse(self.content_root_url())
    }

    pub fn root_directory(&self) -> PackageRoot {
        Utf8PathBuf::from(self.content_root().as_str())
    }

    pub fn out_dir_url(&self) -> Option<&str> {
        self.data().out_dir_url.as_deref()
    }

    pub fn out_dir(&self) -> Option<VfsPath> {
        self.out_dir_url().map(VfsPath::parse)
    }

    pub fn targets(&self) -> impl ExactSizeIterator<Item = Target> + '_ {
        (0..self.data().targets.len()).map(|index| Target {
            pkg: self.clone(),
            index,
        })
    }

    pub fn lib_target(&self) -> Option<Target> {
        self.targets().find(|it| it.kind().is_lib())
    }

    pub fn custom_build_target(&self) -> Option<Target> {
        self.targets().find(|it| it.kind().is_custom_build())
    }

    pub fn has_custom_build_script(&self) -> bool {
        self.custom_build_target().is_some()
    }

    pub fn dependencies(&self) -> impl ExactSizeIterator<Item = Dependency> + '_ {
        (0..self.data().dependencies.len()).map(|index| Dependency {
            owner: self.clone(),
            index,
        })
    }

    /// `cfg` options from the package build script (`build.rs`). `None` if there is no build
    /// script, it was not evaluated successfully or build script evaluation is disabled.
    pub fn cfg_options(&self) -> Option<&CfgOptions> {
        self.data().cfg_options.as_ref()
    }

    /// All features of the package, including optional dependencies.
    pub fn features(&self) -> impl ExactSizeIterator<Item = PackageFeature> + '_ {
        self.data()
            .raw_features
            .keys()
            .map(|name| PackageFeature::new(self.clone(), name.clone()))
    }

    /// Features mapped to their dependency lists, see
    /// [`crate::toolchain::impl_::CargoMetadataPackage::features`].
    pub fn raw_features(&self) -> &IndexMap<FeatureName, Vec<FeatureDep>> {
        &self.data().raw_features
    }

    /// Features enabled from Cargo's point of view.
    pub fn cargo_enabled_features(&self) -> &FxHashSet<FeatureName> {
        &self.data().cargo_enabled_features
    }

    pub fn env(&self) -> &FxHashMap<String, String> {
        &self.data().env
    }

    pub fn feature_state(&self) -> &FxHashMap<FeatureName, FeatureState> {
        static EMPTY: LazyLock<FxHashMap<FeatureName, FeatureState>> =
            LazyLock::new(FxHashMap::default);
        self.workspace
            .0
            .features_state
            .state
            .get(&self.root_directory())
            .unwrap_or(&EMPTY)
    }

    /// Why the feature `name` has its [`Package::feature_state`]; `None` for features that
    /// are disabled because nothing enables them.
    pub fn feature_source(&self, name: &str) -> Option<FeatureSource> {
        self.workspace
            .0
            .features_state
            .source
            .get(&self.root_directory())?
            .get(name)
            .copied()
    }

    pub fn proc_macro_artifact(&self) -> Option<&ProcMacroArtifact> {
        self.data().proc_macro_artifact.as_ref()
    }

    pub fn find_dependency(&self, norm_name: &str) -> Option<Target> {
        if self.norm_name() == norm_name {
            self.lib_target()
        } else {
            self.dependencies()
                .find(|it| it.name() == norm_name)?
                .pkg()
                .lib_target()
        }
    }

    /// Additional (indexable) source roots of the package. They are needed for the stdlib that
    /// has a weird source structure.
    pub fn additional_roots(&self, vfs: &Vfs) -> Vec<VfsPath> {
        if self.origin() != PackageOrigin::Stdlib {
            return Vec::new();
        }
        let relative_paths: &[&str] = match self.name() {
            STD => &["backtrace"],
            CORE => &[
                "stdarch/crates/core_arch",
                "stdarch/crates/std_detect",
                "portable-simd/crates/core_simd",
                "portable-simd/crates/std_float",
            ],
            _ => return Vec::new(),
        };
        let content_root = self.content_root();
        if vfs.find_file(&content_root).is_none() {
            return Vec::new();
        }
        let Some(parent) = content_root.parent() else {
            return Vec::new();
        };
        relative_paths
            .iter()
            .map(|path| parent.join(path))
            .filter(|path| vfs.find_file(path).is_some())
            .collect()
    }
}

impl fmt::Debug for Package {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let data = self.data();
        write!(
            f,
            "Package(name='{}', contentRootUrl='{}', outDirUrl='{}')",
            data.name,
            data.content_root_url,
            data.out_dir_url.as_deref().unwrap_or("null")
        )
    }
}

/// A target (crate) of a [`Package`].
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Target {
    pkg: Package,
    index: usize,
}

impl Target {
    fn data(&self) -> &TargetImpl {
        &self.pkg.data().targets[self.index]
    }

    pub fn pkg(&self) -> &Package {
        &self.pkg
    }

    pub fn name(&self) -> &str {
        &self.data().name
    }

    pub fn norm_name(&self) -> String {
        self.data().norm_name()
    }

    pub fn kind(&self) -> &TargetKind {
        &self.data().kind
    }

    pub fn crate_root_url(&self) -> &str {
        &self.data().crate_root_url
    }

    pub fn crate_root(&self) -> VfsPath {
        VfsPath::parse(self.crate_root_url())
    }

    pub fn edition(&self) -> Edition {
        self.data().edition
    }

    pub fn doctest(&self) -> bool {
        self.data().doctest
    }

    /// See [`crate::toolchain::impl_::CargoMetadataTarget::required_features`].
    pub fn required_features(&self) -> &[FeatureName] {
        &self.data().required_features
    }

    /// The complete `cfg` options of the target: the compiler options combined with the
    /// package and target options.
    pub fn cfg_options(&self) -> &CfgOptions {
        &self.data().cfg_options
    }
}

impl fmt::Debug for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let data = self.data();
        write!(
            f,
            "Target(name='{}', kind={:?}, crateRootUrl='{}')",
            data.name, data.kind, data.crate_root_url
        )
    }
}

/// Whether the stdlib crate `name` exists for targets without an operating system.
fn is_bare_metal_stdlib_crate(name: &str) -> bool {
    matches!(name, "core" | "alloc")
}

/// A dependency of a [`Package`].
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Dependency {
    owner: Package,
    index: usize,
}

impl Dependency {
    fn data(&self) -> &DependencyImpl {
        &self.owner.data().dependencies[self.index]
    }

    /// The package the dependency points to.
    pub fn pkg(&self) -> Package {
        self.owner.workspace.package(self.data().pkg)
    }

    /// The package that has the dependency.
    pub fn owner(&self) -> &Package {
        &self.owner
    }

    /// The (normalized) name under which the dependency is available in code.
    pub fn name(&self) -> &str {
        &self.data().name
    }

    /// The name of the dependency in `dep_name/feature` feature dependencies.
    pub fn cargo_feature_dependency_package_name(&self) -> &str {
        &self.data().cargo_feature_dependency_package_name
    }

    pub fn dep_kinds(&self) -> &[DepKindInfo] {
        &self.data().dep_kinds
    }

    pub fn is_optional(&self) -> bool {
        self.data().is_optional
    }

    pub fn are_default_features_enabled(&self) -> bool {
        self.data().are_default_features_enabled
    }

    /// Features requested for the dependency. For
    ///
    /// ```toml
    /// [dependencies.foo]
    /// version = "*"
    /// features = ["bar", "baz"]
    /// ```
    ///
    /// features `bar` and `baz` are required for dependency `foo`.
    pub fn required_features(&self) -> &FxHashSet<String> {
        &self.data().required_features
    }
}

impl fmt::Debug for Dependency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl fmt::Display for Dependency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use indexmap::IndexSet;

    use super::*;
    use crate::project::workspace::CargoWorkspaceDataDependency;
    use crate::toolchain::impl_::CargoMetadataRawDependency;

    pub(crate) fn target(root: &str, name: &str, kind: TargetKind) -> CargoWorkspaceDataTarget {
        CargoWorkspaceDataTarget {
            crate_root_url: format!("memory:///{root}/{name}.rs"),
            name: name.to_owned(),
            kind,
            edition: Edition::Edition2021,
            doctest: true,
            required_features: Vec::new(),
        }
    }

    pub(crate) fn lib(root: &str, name: &str) -> CargoWorkspaceDataTarget {
        target(root, name, TargetKind::Lib(LibKinds::of(&[LibKind::Lib])))
    }

    pub(crate) fn package(
        name: &str,
        origin: PackageOrigin,
        targets: Vec<CargoWorkspaceDataTarget>,
        features: &[(&str, &[&str])],
    ) -> CargoWorkspaceDataPackage {
        CargoWorkspaceDataPackage {
            id: format!("{name} 1.0.0"),
            content_root_url: format!("memory:///{name}"),
            name: name.to_owned(),
            version: "1.0.0".to_owned(),
            targets,
            source: None,
            origin,
            edition: Edition::Edition2021,
            features: features
                .iter()
                .map(|(name, deps)| {
                    (
                        name.to_string(),
                        deps.iter().map(|it| it.to_string()).collect(),
                    )
                })
                .collect(),
            enabled_features: FxHashSet::default(),
            cfg_options: None,
            env: FxHashMap::default(),
            out_dir_url: None,
            proc_macro_artifact: None,
        }
    }

    fn dependency(id: &str, name: Option<&str>, kind: DepKind) -> CargoWorkspaceDataDependency {
        CargoWorkspaceDataDependency {
            id: id.to_owned(),
            name: name.map(str::to_owned),
            dep_kinds: vec![DepKindInfo::new(kind)],
        }
    }

    fn raw_dependency(
        name: &str,
        rename: Option<&str>,
        optional: bool,
        uses_default_features: bool,
        features: &[&str],
    ) -> CargoMetadataRawDependency {
        CargoMetadataRawDependency {
            name: name.to_owned(),
            rename: rename.map(str::to_owned),
            kind: None,
            target: None,
            optional,
            uses_default_features,
            features: features.iter().map(|it| it.to_string()).collect(),
            path: None,
        }
    }

    /// `app` depends on `foo-bar` (renamed to `fb`, with feature `x` and no default features),
    /// on optional `baz` and on the proc macro `derive` as a dev-dependency.
    fn workspace() -> CargoWorkspace {
        let packages = vec![
            package(
                "app",
                PackageOrigin::Workspace,
                vec![
                    target("app", "app", TargetKind::Bin),
                    lib("app", "app"),
                    target("app", "build", TargetKind::CustomBuild),
                ],
                &[
                    ("default", &["fb/x"]),
                    ("extra", &["baz/y"]),
                    ("baz", &["dep:baz"]),
                ],
            ),
            package(
                "foo-bar",
                PackageOrigin::Dependency,
                vec![lib("foo-bar", "foo-bar")],
                &[("default", &["z"]), ("x", &[]), ("z", &[]), ("unused", &[])],
            ),
            package(
                "baz",
                PackageOrigin::Dependency,
                vec![lib("baz", "baz")],
                &[("y", &[]), ("default", &[])],
            ),
            package(
                "derive",
                PackageOrigin::Dependency,
                vec![target(
                    "derive",
                    "derive",
                    TargetKind::Lib(LibKinds::of(&[LibKind::ProcMacro])),
                )],
                &[],
            ),
        ];
        let dependencies = FxHashMap::from_iter([(
            "app 1.0.0".to_owned(),
            IndexSet::from_iter([
                dependency("foo-bar 1.0.0", Some("fb"), DepKind::Normal),
                dependency("baz 1.0.0", None, DepKind::Normal),
                dependency("derive 1.0.0", None, DepKind::Development),
                dependency("missing 1.0.0", None, DepKind::Normal),
            ]),
        )]);
        let mut derive_raw = raw_dependency("derive", None, false, true, &[]);
        derive_raw.kind = Some("dev".to_owned());
        let raw_dependencies = FxHashMap::from_iter([(
            "app 1.0.0".to_owned(),
            vec![
                raw_dependency("foo-bar", Some("fb"), false, false, &["x"]),
                raw_dependency("baz", None, true, true, &[]),
                derive_raw,
            ],
        )]);
        let data = CargoWorkspaceData {
            packages,
            dependencies,
            raw_dependencies,
            workspace_root_url: Some("memory:///app".to_owned()),
        };
        CargoWorkspace::deserialize(
            Utf8PathBuf::from("/app/Cargo.toml"),
            &data,
            CfgOptions::default(),
            CargoConfig::default(),
        )
    }

    fn state_of(pkg: &Package, feature: &str) -> Option<FeatureState> {
        pkg.feature_state().get(feature).copied()
    }

    #[test]
    fn deserialize() {
        let workspace = workspace();
        assert_eq!(workspace.content_root(), "/app");
        assert_eq!(workspace.packages().len(), 4);
        assert!(!workspace.has_standard_library());

        let app = workspace.find_package_by_id("app 1.0.0").unwrap();
        assert_eq!(app.name(), "app");
        assert_eq!(app.workspace(), &workspace);
        assert!(app.has_custom_build_script());
        assert_eq!(app.lib_target().unwrap().name(), "app");
        assert_eq!(app.root_directory(), "/app");

        let dependencies: Vec<Dependency> = app.dependencies().collect();
        let names: Vec<&str> = dependencies.iter().map(Dependency::name).collect();
        assert_eq!(names, ["fb", "baz", "derive"]);

        let fb = &dependencies[0];
        assert_eq!(fb.pkg().name(), "foo-bar");
        assert_eq!(fb.cargo_feature_dependency_package_name(), "fb");
        assert!(!fb.is_optional());
        assert!(!fb.are_default_features_enabled());
        assert_eq!(
            fb.required_features(),
            &FxHashSet::from_iter(["x".to_owned()])
        );

        let baz = &dependencies[1];
        assert_eq!(baz.cargo_feature_dependency_package_name(), "baz");
        assert!(baz.is_optional());
        assert!(baz.are_default_features_enabled());

        let derive = &dependencies[2];
        assert_eq!(derive.dep_kinds(), [DepKindInfo::new(DepKind::Development)]);
        assert!(derive.are_default_features_enabled());

        assert_eq!(app.find_dependency("app").unwrap().pkg(), &app);
        assert_eq!(app.find_dependency("fb").unwrap().pkg().name(), "foo-bar");
        assert_eq!(app.find_dependency("foo_bar"), None);

        let foo_bar = workspace.find_package_by_name("foo_bar", None).unwrap();
        assert_eq!(foo_bar, fb.pkg());
        assert_eq!(workspace.find_package_by_name("foo-bar", Some(true)), None);
        assert_eq!(
            workspace.find_package_by_name("foo-bar", Some(false)),
            Some(foo_bar)
        );
    }

    #[test]
    fn targets() {
        let workspace = workspace();
        let root = VfsPath::parse("memory:///derive/derive.rs");
        let target = workspace.find_target_by_crate_root(&root).unwrap();
        assert_eq!(target.pkg().name(), "derive");
        assert!(target.kind().is_proc_macro());
        assert!(target.cfg_options().is_name_enabled("proc_macro"));
        assert!(target.cfg_options().is_name_enabled("unix"));
        assert!(workspace.is_crate_root(&VfsPath::parse("memory:///app/build.rs")));
        assert!(!workspace.is_crate_root(&VfsPath::parse("memory:///app/main.rs")));

        let app = workspace.find_package_by_id("app 1.0.0").unwrap();
        let bin = app.targets().next().unwrap();
        assert!(bin.kind().can_have_main_function());
        assert!(!bin.cfg_options().is_name_enabled("proc_macro"));
        assert_eq!(bin.crate_root(), VfsPath::new_memory("/app/app.rs"));
        assert_eq!(
            app.custom_build_target().unwrap().kind().name(),
            "custom-build"
        );
    }

    #[test]
    fn with_edition_and_cfg_options() {
        let workspace = workspace();
        let edited = workspace.with_edition(Edition::Edition2015);
        assert_ne!(edited, workspace);
        for pkg in edited.packages() {
            assert_eq!(pkg.edition(), Edition::Edition2015);
            assert!(pkg.targets().all(|it| it.edition() == Edition::Edition2015));
        }
        let app = edited.find_package_by_id("app 1.0.0").unwrap();
        assert_eq!(app.dependencies().len(), 3);
        assert_eq!(
            app.dependencies().next().unwrap().pkg().workspace(),
            &edited
        );

        let with_cfg = workspace.with_cfg_options(CfgOptions::parse(&["windows"]));
        let app = with_cfg.find_package_by_id("app 1.0.0").unwrap();
        let target = app.targets().next().unwrap();
        assert!(target.cfg_options().is_name_enabled("windows"));
        assert!(!target.cfg_options().is_name_enabled("unix"));
        assert_eq!(app.dependencies().len(), 3);
    }

    #[test]
    fn infer_feature_state() {
        let workspace = workspace()
            .with_feature_activation(FeatureActivation::All)
            .with_disabled_features(&FxHashMap::default());
        let app = workspace.find_package_by_id("app 1.0.0").unwrap();
        let foo_bar = workspace.find_package_by_id("foo-bar 1.0.0").unwrap();
        let baz = workspace.find_package_by_id("baz 1.0.0").unwrap();

        for feature in ["default", "extra", "baz"] {
            assert_eq!(
                state_of(&app, feature),
                Some(FeatureState::Enabled),
                "{feature}"
            );
        }
        // `fb/x` from `app/default` and the `features = ["x"]` of the dependency, but default
        // features of `foo-bar` are disabled
        assert_eq!(state_of(&foo_bar, "x"), Some(FeatureState::Enabled));
        assert_eq!(state_of(&foo_bar, "default"), Some(FeatureState::Disabled));
        assert_eq!(state_of(&foo_bar, "z"), Some(FeatureState::Disabled));
        assert_eq!(state_of(&foo_bar, "unused"), Some(FeatureState::Disabled));
        assert_eq!(state_of(&baz, "y"), Some(FeatureState::Enabled));
        assert_eq!(state_of(&baz, "default"), Some(FeatureState::Enabled));

        let disabled = FxHashMap::from_iter([(
            app.root_directory(),
            FxHashSet::from_iter(["baz".to_owned(), "not_a_feature".to_owned()]),
        )]);
        let workspace = workspace.with_disabled_features(&disabled);
        let app = workspace.find_package_by_id("app 1.0.0").unwrap();
        let baz = workspace.find_package_by_id("baz 1.0.0").unwrap();
        assert_eq!(state_of(&app, "baz"), Some(FeatureState::Disabled));
        // `extra` enables the optional dependency `baz` and therefore depends on `app/baz`
        assert_eq!(state_of(&app, "extra"), Some(FeatureState::Disabled));
        assert_eq!(state_of(&app, "default"), Some(FeatureState::Enabled));
        assert_eq!(state_of(&baz, "y"), Some(FeatureState::Disabled));
        assert_eq!(state_of(&baz, "default"), Some(FeatureState::Enabled));
        assert_eq!(app.dependencies().len(), 3);
    }

    #[test]
    fn only_default_features_are_enabled_initially() {
        let workspace = workspace();
        assert_eq!(
            workspace.feature_activation(),
            FeatureActivation::CargoDefault
        );
        let workspace = workspace.with_disabled_features(&FxHashMap::default());
        let app = workspace.find_package_by_id("app 1.0.0").unwrap();
        let foo_bar = workspace.find_package_by_id("foo-bar 1.0.0").unwrap();
        let baz = workspace.find_package_by_id("baz 1.0.0").unwrap();

        assert_eq!(state_of(&app, "default"), Some(FeatureState::Enabled));
        assert_eq!(app.feature_source("default"), Some(FeatureSource::Default));
        assert_eq!(state_of(&app, "extra"), Some(FeatureState::Disabled));
        assert_eq!(app.feature_source("extra"), None);
        assert_eq!(state_of(&app, "baz"), Some(FeatureState::Disabled));
        assert_eq!(state_of(&foo_bar, "x"), Some(FeatureState::Enabled));
        assert_eq!(foo_bar.feature_source("x"), Some(FeatureSource::Dependency));
        assert_eq!(state_of(&foo_bar, "z"), Some(FeatureState::Disabled));
        assert_eq!(state_of(&baz, "y"), Some(FeatureState::Disabled));

        let enabled = FxHashMap::from_iter([(
            app.root_directory(),
            FxHashSet::from_iter(["extra".to_owned()]),
        )]);
        let workspace = workspace.with_feature_overrides(&enabled, &FxHashMap::default());
        let app = workspace.find_package_by_id("app 1.0.0").unwrap();
        let baz = workspace.find_package_by_id("baz 1.0.0").unwrap();
        assert_eq!(state_of(&app, "extra"), Some(FeatureState::Enabled));
        assert_eq!(app.feature_source("extra"), Some(FeatureSource::User));
        assert_eq!(state_of(&app, "baz"), Some(FeatureState::Enabled));
        assert_eq!(app.feature_source("baz"), Some(FeatureSource::Implied));
        assert_eq!(state_of(&baz, "y"), Some(FeatureState::Enabled));
        assert_eq!(baz.feature_source("y"), Some(FeatureSource::Implied));

        // Disabling wins over enabling
        let workspace = workspace.with_feature_overrides(&enabled, &enabled);
        let app = workspace.find_package_by_id("app 1.0.0").unwrap();
        assert_eq!(state_of(&app, "extra"), Some(FeatureState::Disabled));
        assert_eq!(app.feature_source("extra"), Some(FeatureSource::User));
    }

    #[test]
    fn non_cumulative_features_start_disabled() {
        let packages = vec![package(
            "net",
            PackageOrigin::Workspace,
            vec![lib("net", "net")],
            &[
                ("default", &["tls-rustls"]),
                ("tls-rustls", &[]),
                ("tls-openssl", &[]),
            ],
        )];
        let data = CargoWorkspaceData {
            packages,
            ..CargoWorkspaceData::default()
        };
        let workspace = CargoWorkspace::deserialize(
            Utf8PathBuf::from("/net/Cargo.toml"),
            &data,
            CfgOptions::default(),
            CargoConfig::default(),
        )
        .with_disabled_features(&FxHashMap::default());
        let net = workspace.find_package_by_id("net 1.0.0").unwrap();
        assert_eq!(state_of(&net, "tls-rustls"), Some(FeatureState::Enabled));
        assert_eq!(
            net.feature_source("tls-rustls"),
            Some(FeatureSource::Implied)
        );
        assert_eq!(state_of(&net, "tls-openssl"), Some(FeatureState::Disabled));

        let all = workspace
            .with_feature_activation(FeatureActivation::All)
            .with_disabled_features(&FxHashMap::default());
        let net = all.find_package_by_id("net 1.0.0").unwrap();
        assert_eq!(state_of(&net, "tls-openssl"), Some(FeatureState::Enabled));
        assert_eq!(
            net.feature_source("tls-openssl"),
            Some(FeatureSource::Default)
        );
    }

    #[test]
    fn with_cargo_features() {
        let workspace = workspace();
        let app = workspace.find_package_by_id("app 1.0.0").unwrap();
        let workspace = workspace.with_cargo_features([
            (PackageFeature::new(app.clone(), "a"), vec!["b".to_owned()]),
            (PackageFeature::new(app.clone(), "b"), vec![]),
        ]);
        let app = workspace.find_package_by_id("app 1.0.0").unwrap();
        assert_eq!(
            app.features().map(|it| it.name).collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(state_of(&app, "a"), Some(FeatureState::Enabled));
        assert_eq!(state_of(&app, "b"), Some(FeatureState::Enabled));
        assert!(app.cargo_enabled_features().contains("a"));
        let foo_bar = workspace.find_package_by_id("foo-bar 1.0.0").unwrap();
        assert_eq!(foo_bar.features().len(), 0);
    }

    fn stdlib(is_part_of_cargo_project: bool) -> StandardLibrary {
        let std_package = |name: &str, origin| CargoWorkspaceDataPackage {
            id: format!("(stdlib) {name}"),
            content_root_url: format!("memory:///rust/library/{name}"),
            ..package(
                name,
                origin,
                vec![lib(&format!("rust/library/{name}"), "lib")],
                &[],
            )
        };
        let mut std_package_data = std_package("std", PackageOrigin::Stdlib);
        std_package_data.targets[0].name = "std".to_owned();
        let mut core_package_data = std_package("core", PackageOrigin::Stdlib);
        core_package_data.targets[0].name = "core".to_owned();
        let mut libc_package_data = std_package("libc", PackageOrigin::StdlibDependency);
        libc_package_data.targets[0].name = "libc".to_owned();
        let stdlib_dependency =
            |id: &str| dependency(&format!("(stdlib) {id}"), None, DepKind::Stdlib);
        StandardLibrary {
            workspace_data: CargoWorkspaceData {
                packages: vec![std_package_data, core_package_data, libc_package_data],
                dependencies: FxHashMap::from_iter([(
                    "(stdlib) std".to_owned(),
                    IndexSet::from_iter([stdlib_dependency("core"), stdlib_dependency("libc")]),
                )]),
                raw_dependencies: FxHashMap::default(),
                workspace_root_url: None,
            },
            is_hardcoded: true,
            is_part_of_cargo_project,
        }
    }

    #[test]
    fn with_stdlib() {
        let workspace = workspace().with_stdlib(&stdlib(false), CfgOptions::empty(), None);
        assert!(workspace.has_standard_library());
        assert_eq!(workspace.packages().len(), 7);

        let app = workspace.find_package_by_id("app 1.0.0").unwrap();
        let names: Vec<String> = app.dependencies().map(|it| it.name().to_owned()).collect();
        assert_eq!(names, ["fb", "baz", "derive", "std", "core"]);
        let std_dependency = app.dependencies().nth(3).unwrap();
        assert_eq!(
            std_dependency.dep_kinds(),
            [DepKindInfo::new(DepKind::Stdlib)]
        );

        let std = workspace.find_package_by_name("std", Some(true)).unwrap();
        // Hardcoded stdlib crates get the 2015 edition without a known toolchain version
        assert_eq!(std.edition(), Edition::Edition2015);
        let std_dependencies: Vec<String> =
            std.dependencies().map(|it| it.name().to_owned()).collect();
        assert_eq!(std_dependencies, ["core", "libc"]);

        let target = app.targets().next().unwrap();
        assert!(!target.cfg_options().is_name_enabled("unix"));
    }

    #[test]
    fn bare_metal_targets_see_std_only_from_build_scripts_and_proc_macros() {
        let cfg_options = CfgOptions::parse(&["target_os=\"none\"", "target_arch=\"arm\""]);
        let workspace = workspace().with_stdlib(&stdlib(false), cfg_options, None);
        let stdlib_dependencies = |name: &str| -> Vec<(String, Vec<DepKind>)> {
            let pkg = workspace.find_package_by_name(name, Some(false)).unwrap();
            pkg.dependencies()
                .filter(|it| it.pkg().origin() == PackageOrigin::Stdlib)
                .map(|it| {
                    let kinds = it.dep_kinds().iter().map(|kind| kind.kind).collect();
                    (it.name().to_owned(), kinds)
                })
                .collect()
        };
        let bare_metal = [
            ("std".to_owned(), vec![DepKind::Build]),
            ("core".to_owned(), vec![DepKind::Stdlib]),
        ];
        assert_eq!(stdlib_dependencies("app"), bare_metal);
        assert_eq!(stdlib_dependencies("foo-bar"), bare_metal);
        assert_eq!(
            stdlib_dependencies("derive"),
            [
                ("std".to_owned(), vec![DepKind::Stdlib]),
                ("core".to_owned(), vec![DepKind::Stdlib]),
            ]
        );
    }

    #[test]
    fn with_stdlib_as_part_of_project() {
        let mut data_packages: Vec<_> = workspace().packages_data();
        let mut std_member = package(
            "std",
            PackageOrigin::Workspace,
            vec![lib("rust/library/std", "std")],
            &[],
        );
        std_member.content_root_url = "memory:///rust/library/std".to_owned();
        data_packages.push(std_member);
        let data = CargoWorkspaceData {
            packages: data_packages,
            ..CargoWorkspaceData::default()
        };
        let workspace = CargoWorkspace::deserialize(
            Utf8PathBuf::from("/rust/Cargo.toml"),
            &data,
            CfgOptions::default(),
            CargoConfig::default(),
        );
        let workspace = workspace.with_stdlib(&stdlib(true), CfgOptions::default(), None);
        let std = workspace.find_package_by_id("std 1.0.0").unwrap();
        assert_eq!(std.origin(), PackageOrigin::Stdlib);
        assert_eq!(workspace.packages().len(), 5);
        // `std` keeps its own id, and its stdlib dependency on `core` is dropped since `core`
        // is not a part of the project
        assert_eq!(std.dependencies().len(), 0);
        let app = workspace.find_package_by_id("app 1.0.0").unwrap();
        let names: Vec<String> = app.dependencies().map(|it| it.name().to_owned()).collect();
        assert_eq!(names, ["std"]);
    }

    #[test]
    fn with_implicit_dependency() {
        let workspace = workspace().with_stdlib(&stdlib(false), CfgOptions::empty(), None);
        let implicit = package(
            "implicit",
            PackageOrigin::Dependency,
            vec![lib("implicit", "implicit")],
            &[],
        );
        let workspace = workspace.with_implicit_dependency(implicit);
        let implicit = workspace.find_package_by_id("implicit 1.0.0").unwrap();
        let names: Vec<String> = implicit
            .dependencies()
            .map(|it| it.name().to_owned())
            .collect();
        assert_eq!(names, ["std", "core"]);

        let app = workspace.find_package_by_id("app 1.0.0").unwrap();
        assert_eq!(app.dependencies().last().unwrap().pkg(), implicit);
        let std = workspace.find_package_by_name("std", Some(true)).unwrap();
        assert!(std.dependencies().all(|it| it.name() != "implicit"));
    }

    #[test]
    fn debug_output() {
        let workspace = workspace();
        let app = workspace.find_package_by_id("app 1.0.0").unwrap();
        assert_eq!(
            format!("{app:?}"),
            "Package(name='app', contentRootUrl='memory:///app', outDirUrl='null')"
        );
        assert!(
            format!("{workspace:?}").starts_with("Workspace(packages=[\n    Package(name='app'")
        );
        assert_eq!(app.dependencies().next().unwrap().to_string(), "fb");
    }
}
