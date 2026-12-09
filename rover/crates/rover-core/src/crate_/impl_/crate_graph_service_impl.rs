//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/crate/impl/CrateGraphServiceImpl.kt

use std::fmt;
use std::mem;
use std::sync::Arc;

use camino::Utf8Path;
use indexmap::IndexSet;
use parking_lot::Mutex;
use rover_base::ids::FileId;
use rover_base::mod_tracker::{AtomicModificationCounter, Revision};
use rover_base::openapiext::is_unit_test_mode;
use rover_base::stdext::UtilsPathExt;
use rover_base::vfs::{Vfs, VfsEventKind, VfsListenerId, VfsPath};
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::workspace::{
    DepKind, Dependency as CargoDependency, FeatureState, Package, PackageOrigin, PackageRoot,
    ProcMacroArtifact, Target, TargetKind,
};
use rover_db::RoverDb;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::crate_::impl_::cargo_based_crate::CargoBasedCrate;
use crate::crate_::impl_::util::CrateGraphTestmarks;
use crate::crate_::{CrateGraphService, CratePersistentId, CrateRef, Dependency};

/// The production [`CrateGraphService`]: lowers the packages of all Cargo projects to crates.
/// The graph is rebuilt once the Cargo projects change or files are created or deleted.
pub struct CrateGraphServiceImpl {
    vfs: Arc<Vfs>,
    vfs_listener: VfsListenerId,
    vfs_structure_modifications: Arc<AtomicModificationCounter>,
    crate_graph: Mutex<Option<(CrateGraphStamp, Arc<CrateGraph>)>>,
}

impl CrateGraphServiceImpl {
    pub fn new(db: &RoverDb) -> CrateGraphServiceImpl {
        let vfs = db.vfs().clone();
        let vfs_structure_modifications = Arc::new(AtomicModificationCounter::new());
        let vfs_listener = vfs.subscribe({
            let modifications = vfs_structure_modifications.clone();
            move |events| {
                if events
                    .iter()
                    .any(|event| event.kind != VfsEventKind::Changed)
                {
                    modifications.increment();
                }
            }
        });
        CrateGraphServiceImpl {
            vfs,
            vfs_listener,
            vfs_structure_modifications,
            crate_graph: Mutex::new(None),
        }
    }

    /// Whether the cached crate graph is still valid, i.e. the next query won't rebuild it.
    pub fn has_up_to_date_graph(&self, db: &RoverDb) -> bool {
        let stamp = self.stamp(db);
        self.crate_graph
            .lock()
            .as_ref()
            .is_some_and(|(cached_stamp, _)| *cached_stamp == stamp)
    }

    fn stamp(&self, db: &RoverDb) -> CrateGraphStamp {
        CrateGraphStamp {
            cargo_projects: db.revisions().cargo_rev(),
            vfs_structure: self.vfs_structure_modifications.get(),
        }
    }

    fn crate_graph(&self, db: &RoverDb) -> Arc<CrateGraph> {
        let stamp = self.stamp(db);
        if let Some((cached_stamp, graph)) = &*self.crate_graph.lock()
            && *cached_stamp == stamp
        {
            return graph.clone();
        }
        let cargo_projects = db
            .cargo_projects()
            .map(|service| service.all_projects())
            .unwrap_or_default();
        let graph = Arc::new(build_crate_graph(db.vfs(), &cargo_projects));
        *self.crate_graph.lock() = Some((stamp, graph.clone()));
        graph
    }
}

impl CrateGraphService for CrateGraphServiceImpl {
    fn top_sorted_crates(&self, db: &RoverDb) -> Arc<[CrateRef]> {
        self.crate_graph(db).top_sorted_crates.clone()
    }

    fn find_crate_by_id(&self, db: &RoverDb, id: CratePersistentId) -> Option<CrateRef> {
        self.crate_graph(db).id_to_crate.get(&id).cloned()
    }

    fn find_crate_by_root_mod(&self, db: &RoverDb, root_mod_file: FileId) -> Option<CrateRef> {
        let find_by_file = |file: FileId| self.find_crate_by_id(db, CratePersistentId(file.raw()));
        let path = db.vfs().path(root_mod_file);
        match path.as_ref().and_then(VfsPath::as_local) {
            Some(local) => local.as_std_path().apply_with_symlink(|path| {
                let path = Utf8Path::from_path(path)?;
                find_by_file(db.vfs().file_id(&VfsPath::new_local(path))?)
            }),
            None => find_by_file(root_mod_file),
        }
    }
}

impl Drop for CrateGraphServiceImpl {
    fn drop(&mut self) {
        self.vfs.unsubscribe(self.vfs_listener);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CrateGraphStamp {
    cargo_projects: Revision,
    vfs_structure: u64,
}

struct CrateGraph {
    top_sorted_crates: Arc<[CrateRef]>,
    id_to_crate: FxHashMap<CratePersistentId, CrateRef>,
}

fn build_crate_graph(vfs: &Vfs, cargo_projects: &[Arc<CargoProject>]) -> CrateGraph {
    let mut builder = CrateGraphBuilder::default();
    for cargo_project in cargo_projects {
        let Some(workspace) = cargo_project.workspace() else {
            continue;
        };
        for pkg in workspace.packages() {
            // This should not occur, but if it does, just log the error instead of breaking
            // everything.
            if let Err(error) =
                builder.lower_package(ProjectPackage::new(cargo_project.clone(), pkg))
            {
                tracing::error!("{error}");
            }
        }
    }
    builder.build(vfs)
}

/// Index of a crate in [`CrateGraphBuilder::crates`].
type CrateIdx = usize;

/// Index of a lowered package in [`CrateGraphBuilder::done_states`].
type DoneIdx = usize;

/// A [`CargoBasedCrate`] under construction. Crates are created only once the whole graph is
/// lowered, because lowering of later packages still changes the crates of earlier ones
/// (features, proc macro artifacts, targets and cyclic dev-dependencies).
struct CrateNode {
    cargo_project: Arc<CargoProject>,
    cargo_target: Target,
    dependencies: Vec<NodeDependency>,
    flat_dependencies: IndexSet<CrateIdx>,
    proc_macro_artifact: Option<ProcMacroArtifact>,
    features: FxHashMap<String, FeatureState>,
    cyclic_dev_deps: Vec<NodeDependency>,
}

#[derive(Debug, Clone)]
struct NodeDependency {
    norm_name: String,
    crate_: CrateIdx,
}

#[derive(Default)]
struct CrateGraphBuilder {
    states: FxHashMap<PackageRoot, NodeState>,
    done_states: Vec<DoneState>,
    crates: Vec<CrateNode>,
    top_sorted_crates: Vec<CrateIdx>,
    crates_to_lower_later: Vec<NonLibraryCrates>,
    crates_to_replace_target_later: Vec<ReplaceProjectAndTarget>,
}

struct ReplaceProjectAndTarget {
    state: DoneIdx,
    pkg: ProjectPackage,
}

struct LoweredPackageDependencies {
    build_deps: Vec<NodeDependency>,
    normal_and_non_cyclic_dev_deps: Vec<NodeDependency>,
    cyclic_dev_dependencies: Vec<CargoDependency>,
}

enum SplitDependencies {
    Classified {
        normal: Vec<CargoDependency>,
        dev: Vec<CargoDependency>,
        build: Vec<CargoDependency>,
    },
    /// For old Cargo versions prior to `1.41.0`.
    Unclassified { dependencies: Vec<CargoDependency> },
}

struct LoweredAndCyclicDependencies {
    lowered: Vec<NodeDependency>,
    cyclic: Vec<CargoDependency>,
}

struct NonLibraryCrates {
    pkg: ProjectPackage,
    done_state: DoneIdx,
    normal_and_non_cyclic_test_deps: Vec<NodeDependency>,
    cyclic_dev_dependencies: Vec<CargoDependency>,
    flat_normal_and_non_cyclic_dev_deps: IndexSet<CrateIdx>,
}

impl CrateGraphBuilder {
    fn lower_package(&mut self, pkg: ProjectPackage) -> Result<Option<CrateIdx>, CyclicGraphError> {
        match self.states.get(&pkg.root_directory) {
            Some(&NodeState::Done(done)) => {
                let state = &mut self.done_states[done];
                let lib_crate = state.lib_crate;
                if state.pkgs.insert(pkg.pkg.clone()) {
                    // Duplicated package found. This can occur if a package is used in multiple
                    // Cargo projects. Merging them into a single crate.
                    if let Some(lib_crate) = lib_crate {
                        let node = &mut self.crates[lib_crate];
                        node.features = merge_features(pkg.pkg.feature_state(), &node.features);
                    }

                    // Prefer workspace target
                    let is_workspace = pkg.pkg.origin() == PackageOrigin::Workspace;

                    // It's possible that there are two packages, but only one of them has a
                    // valid proc macro artifact
                    if let Some(artifact) = pkg.pkg.proc_macro_artifact()
                        && let Some(lib_crate) = lib_crate
                    {
                        self.crates[lib_crate].proc_macro_artifact = Some(artifact.clone());
                    }

                    if is_workspace {
                        self.crates_to_replace_target_later
                            .push(ReplaceProjectAndTarget { state: done, pkg });
                    }
                }
                return Ok(lib_crate);
            }
            Some(NodeState::Processing) => return Err(CyclicGraphError::new(pkg.pkg.name())),
            None => {
                self.states
                    .insert(pkg.root_directory.clone(), NodeState::Processing);
            }
        }

        let LoweredPackageDependencies {
            build_deps,
            normal_and_non_cyclic_dev_deps,
            cyclic_dev_dependencies,
        } = self.lower_package_dependencies(&pkg)?;

        let custom_build_crate = pkg.pkg.custom_build_target().map(|target| {
            let flat_build_deps = self.flatten_top_sorted_deps(&build_deps);
            self.add_crate(&pkg, target, build_deps, flat_build_deps, None)
        });
        self.top_sorted_crates.extend(custom_build_crate);

        let flat_normal_and_non_cyclic_dev_deps =
            self.flatten_top_sorted_deps(&normal_and_non_cyclic_dev_deps);
        let lib_crate = pkg.pkg.lib_target().map(|lib_target| {
            self.add_crate(
                &pkg,
                lib_target,
                normal_and_non_cyclic_dev_deps.clone(),
                flat_normal_and_non_cyclic_dev_deps.clone(),
                pkg.pkg.proc_macro_artifact().cloned(),
            )
        });

        let done = self.done_states.len();
        self.done_states.push(DoneState {
            lib_crate,
            non_library_crates: custom_build_crate.into_iter().collect(),
            pkgs: FxHashSet::from_iter([pkg.pkg.clone()]),
        });
        self.states
            .insert(pkg.root_directory.clone(), NodeState::Done(done));
        self.top_sorted_crates.extend(lib_crate);

        self.lower_non_library_crates_later(NonLibraryCrates {
            pkg,
            done_state: done,
            normal_and_non_cyclic_test_deps: normal_and_non_cyclic_dev_deps,
            cyclic_dev_dependencies,
            flat_normal_and_non_cyclic_dev_deps,
        })?;

        Ok(lib_crate)
    }

    fn add_crate(
        &mut self,
        pkg: &ProjectPackage,
        cargo_target: Target,
        dependencies: Vec<NodeDependency>,
        flat_dependencies: IndexSet<CrateIdx>,
        proc_macro_artifact: Option<ProcMacroArtifact>,
    ) -> CrateIdx {
        let features = cargo_target.pkg().feature_state().clone();
        self.crates.push(CrateNode {
            cargo_project: pkg.project.clone(),
            cargo_target,
            dependencies,
            flat_dependencies,
            proc_macro_artifact,
            features,
            cyclic_dev_deps: Vec::new(),
        });
        self.crates.len() - 1
    }

    fn flatten_top_sorted_deps(&self, deps: &[NodeDependency]) -> IndexSet<CrateIdx> {
        let mut flat_deps = IndexSet::new();
        for dep in deps {
            flat_deps.extend(self.crates[dep.crate_].flat_dependencies.iter().copied());
            flat_deps.insert(dep.crate_);
        }
        flat_deps
    }

    fn replace_project_and_target(&mut self, replace: ReplaceProjectAndTarget) {
        let state = &self.done_states[replace.state];
        let pkg = &replace.pkg;
        if let Some(lib_crate) = state.lib_crate
            && let Some(lib_target) = pkg.pkg.lib_target()
        {
            let node = &mut self.crates[lib_crate];
            node.cargo_target = lib_target;
            node.cargo_project = pkg.project.clone();
        }
        for &crate_ in &state.non_library_crates {
            let node = &mut self.crates[crate_];
            let Some(new_target) = pkg
                .pkg
                .targets()
                .find(|target| target.name() == node.cargo_target.name())
            else {
                continue;
            };
            node.cargo_target = new_target;
            node.cargo_project = pkg.project.clone();
        }
    }

    fn lower_package_dependencies(
        &mut self,
        pkg: &ProjectPackage,
    ) -> Result<LoweredPackageDependencies, CyclicGraphError> {
        match classify(pkg.pkg.dependencies()) {
            SplitDependencies::Classified { normal, dev, build } => {
                let build_deps = self.lower_dependencies(build, pkg)?;
                let mut normal_deps = self.lower_dependencies(normal, pkg)?;
                let LoweredAndCyclicDependencies { lowered, cyclic } =
                    self.lower_dependencies_with_cycles(dev, pkg);
                normal_deps.extend(lowered);
                Ok(LoweredPackageDependencies {
                    build_deps,
                    normal_and_non_cyclic_dev_deps: normal_deps,
                    cyclic_dev_dependencies: cyclic,
                })
            }
            SplitDependencies::Unclassified { dependencies } => {
                // Here we can't distinguish normal/dev/build dependencies because of old Cargo
                // (prior to `1.41.0`).
                let LoweredAndCyclicDependencies { lowered, cyclic } =
                    self.lower_dependencies_with_cycles(dependencies, pkg);
                Ok(LoweredPackageDependencies {
                    build_deps: lowered.clone(),
                    normal_and_non_cyclic_dev_deps: lowered,
                    cyclic_dev_dependencies: cyclic,
                })
            }
        }
    }

    fn lower_dependencies(
        &mut self,
        deps: impl IntoIterator<Item = CargoDependency>,
        pkg: &ProjectPackage,
    ) -> Result<Vec<NodeDependency>, CyclicGraphError> {
        let mut lowered = Vec::new();
        for dep in deps {
            match self.lower_package(ProjectPackage::new(pkg.project.clone(), dep.pkg())) {
                Ok(Some(crate_)) => lowered.push(NodeDependency {
                    norm_name: dep.name().to_owned(),
                    crate_,
                }),
                Ok(None) => {}
                Err(mut error) => {
                    self.states.remove(&pkg.root_directory);
                    error.push_crate(pkg.pkg.name());
                    return Err(error);
                }
            }
        }
        Ok(lowered)
    }

    fn lower_dependencies_with_cycles(
        &mut self,
        dev_dependencies: Vec<CargoDependency>,
        pkg: &ProjectPackage,
    ) -> LoweredAndCyclicDependencies {
        let mut lowered = Vec::new();
        let mut cyclic = Vec::new();
        for dep in dev_dependencies {
            match self.lower_package(ProjectPackage::new(pkg.project.clone(), dep.pkg())) {
                Ok(Some(crate_)) => lowered.push(NodeDependency {
                    norm_name: dep.name().to_owned(),
                    crate_,
                }),
                Ok(None) => {}
                // This can occur because `dev-dependencies` can depend on this package
                Err(_) => {
                    CrateGraphTestmarks::CYCLIC_DEV_DEPENDENCY.hit();
                    cyclic.push(dep);
                }
            }
        }
        LoweredAndCyclicDependencies { lowered, cyclic }
    }

    fn lower_non_library_crates_later(
        &mut self,
        ctx: NonLibraryCrates,
    ) -> Result<(), CyclicGraphError> {
        if ctx.cyclic_dev_dependencies.is_empty() {
            self.lower_non_library_crates(ctx)
        } else {
            self.crates_to_lower_later.push(ctx);
            Ok(())
        }
    }

    fn lower_non_library_crates(&mut self, ctx: NonLibraryCrates) -> Result<(), CyclicGraphError> {
        let NonLibraryCrates {
            pkg,
            done_state,
            normal_and_non_cyclic_test_deps,
            cyclic_dev_dependencies,
            flat_normal_and_non_cyclic_dev_deps,
        } = ctx;
        let cyclic_dev_deps = self.lower_dependencies(cyclic_dev_dependencies, &pkg)?;
        let mut deps_with_lib = normal_and_non_cyclic_test_deps;
        deps_with_lib.extend(cyclic_dev_deps.iter().cloned());

        let lib_crate = self.done_states[done_state].lib_crate;
        let flat_deps_with_lib = match lib_crate {
            Some(lib_crate) => {
                let mut flat_deps = flat_normal_and_non_cyclic_dev_deps;
                flat_deps.extend(self.flatten_top_sorted_deps(&cyclic_dev_deps));
                flat_deps.insert(lib_crate);
                deps_with_lib.push(NodeDependency {
                    norm_name: self.crates[lib_crate].cargo_target.norm_name(),
                    crate_: lib_crate,
                });
                flat_deps
            }
            None => flat_normal_and_non_cyclic_dev_deps,
        };

        let targets: Vec<Target> = pkg
            .pkg
            .targets()
            .filter(|target| !target.kind().is_lib() && *target.kind() != TargetKind::CustomBuild)
            .collect();
        let non_library_crates: Vec<CrateIdx> = targets
            .into_iter()
            .map(|target| {
                self.add_crate(
                    &pkg,
                    target,
                    deps_with_lib.clone(),
                    flat_deps_with_lib.clone(),
                    None,
                )
            })
            .collect();

        self.done_states[done_state]
            .non_library_crates
            .extend(&non_library_crates);
        self.top_sorted_crates.extend(non_library_crates);
        if !cyclic_dev_deps.is_empty()
            && let Some(lib_crate) = lib_crate
        {
            self.crates[lib_crate].cyclic_dev_deps = cyclic_dev_deps;
        }
        Ok(())
    }

    fn build(mut self, vfs: &Vfs) -> CrateGraph {
        for ctx in mem::take(&mut self.crates_to_lower_later) {
            if let Err(error) = self.lower_non_library_crates(ctx) {
                tracing::error!("{error}");
            }
        }
        for replace in mem::take(&mut self.crates_to_replace_target_later) {
            self.replace_project_and_target(replace);
        }

        let crates = self.create_crates(vfs);
        let top_sorted_crates: Vec<CrateRef> = self
            .top_sorted_crates
            .iter()
            .filter_map(|&idx| crates[idx].clone())
            .map(|crate_| crate_ as CrateRef)
            .collect();

        assert_top_sorted(&top_sorted_crates);

        let mut id_to_crate = FxHashMap::default();
        for crate_ in &top_sorted_crates {
            check_invariants(crate_);
            if let Some(id) = crate_.id() {
                id_to_crate.insert(id, crate_.clone());
            }
        }
        CrateGraph {
            top_sorted_crates: top_sorted_crates.into(),
            id_to_crate,
        }
    }

    /// Creates the crates of all nodes in topological order, so that dependencies always exist
    /// before their dependents.
    fn create_crates(&self, vfs: &Vfs) -> Vec<Option<Arc<CargoBasedCrate>>> {
        let mut crates: Vec<Option<Arc<CargoBasedCrate>>> = vec![None; self.crates.len()];
        let lower_deps = |crates: &[Option<Arc<CargoBasedCrate>>], deps: &[NodeDependency]| {
            deps.iter()
                .filter_map(|dep| {
                    let crate_ = crates[dep.crate_].clone();
                    if crate_.is_none() {
                        tracing::error!("dependency `{}` is not top sorted", dep.norm_name);
                    }
                    Some((dep.norm_name.clone(), crate_?))
                })
                .collect::<Vec<_>>()
        };

        for &idx in &self.top_sorted_crates {
            let node = &self.crates[idx];
            let dependencies = lower_deps(&crates, &node.dependencies)
                .into_iter()
                .map(|(norm_name, crate_)| Dependency::new(norm_name, crate_ as CrateRef))
                .collect();
            let flat_dependencies = node
                .flat_dependencies
                .iter()
                .filter_map(|&dep| crates[dep].clone())
                .map(|crate_| crate_ as CrateRef)
                .collect();
            crates[idx] = Some(Arc::new(CargoBasedCrate::new(
                vfs,
                node.cargo_project.clone(),
                node.cargo_target.clone(),
                dependencies,
                flat_dependencies,
                node.proc_macro_artifact.clone(),
                node.features.clone(),
            )));
        }

        // Every crate registers itself as a reverse dependency of its dependencies, in order of
        // creation of the crates.
        for (node, crate_) in self.crates.iter().zip(&crates) {
            let Some(crate_) = crate_ else { continue };
            for dep in &node.dependencies {
                if let Some(dep_crate) = &crates[dep.crate_] {
                    dep_crate.add_reverse_dependency(crate_);
                }
            }
            if !node.cyclic_dev_deps.is_empty() {
                crate_.set_cyclic_dev_deps(&lower_deps(&crates, &node.cyclic_dev_deps));
            }
        }
        crates
    }
}

fn classify(dependencies: impl Iterator<Item = CargoDependency>) -> SplitDependencies {
    let mut unclassified = Vec::new();
    let mut normal = Vec::new();
    let mut dev = IndexSet::new();
    let mut build = Vec::new();

    for dependency in dependencies {
        let mut visited_dep_kinds = FxHashSet::default();
        for dep_kind in dependency.dep_kinds() {
            // `cargo metadata` sometimes duplicates `dep_kinds` for some reason
            if !visited_dep_kinds.insert(dep_kind.kind) {
                continue;
            }
            match dep_kind.kind {
                DepKind::Stdlib => {
                    normal.push(dependency.clone());
                    build.push(dependency.clone());
                    // No `dev` because all crates that use `dev` dependencies also use
                    // `normal` dependencies
                }
                DepKind::Unclassified => unclassified.push(dependency.clone()),
                DepKind::Normal => normal.push(dependency.clone()),
                DepKind::Development => {
                    dev.insert(dependency.clone());
                }
                DepKind::Build => build.push(dependency.clone()),
            }
        }
    }

    let normal_set: FxHashSet<&CargoDependency> = normal.iter().collect();
    dev.retain(|dependency| !normal_set.contains(dependency));
    drop(normal_set);

    if unclassified.is_empty() {
        SplitDependencies::Classified {
            normal,
            dev: dev.into_iter().collect(),
            build,
        }
    } else {
        // If there is at least one unclassified dependency, then we're on old Cargo and all
        // dependencies are unclassified
        unclassified.extend(normal);
        SplitDependencies::Unclassified {
            dependencies: unclassified,
        }
    }
}

fn check_invariants(crate_: &CrateRef) {
    if !is_unit_test_mode() {
        return;
    }

    assert_top_sorted(crate_.flat_dependencies());

    for dep in crate_.dependencies() {
        assert!(
            crate_.flat_dependencies().contains(&dep.crate_),
            "Error in structure of crate `{crate_:?}`: no `{:?}` dependency in flat_dependencies: {:?}",
            dep.crate_,
            crate_.flat_dependencies(),
        );
    }
}

fn assert_top_sorted<'a>(crates: impl IntoIterator<Item = &'a CrateRef>) {
    if !is_unit_test_mode() {
        return;
    }
    let mut set: FxHashSet<&CrateRef> = FxHashSet::default();
    for crate_ in crates {
        assert!(
            crate_
                .dependencies()
                .iter()
                .all(|dep| set.contains(&dep.crate_)),
            "crates are not topologically sorted: `{crate_:?}`"
        );
        set.insert(crate_);
    }
}

fn merge_features(
    features1: &FxHashMap<String, FeatureState>,
    features2: &FxHashMap<String, FeatureState>,
) -> FxHashMap<String, FeatureState> {
    let mut feature_map = features1.clone();
    for (name, &state2) in features2 {
        feature_map
            .entry(name.clone())
            .and_modify(|state1| {
                *state1 = if *state1 == FeatureState::Enabled || state2 == FeatureState::Enabled {
                    FeatureState::Enabled
                } else {
                    FeatureState::Disabled
                };
            })
            .or_insert(state2);
    }
    feature_map
}

#[derive(Clone)]
struct ProjectPackage {
    project: Arc<CargoProject>,
    pkg: Package,
    // Extracted to a field due to performance reasons
    root_directory: PackageRoot,
}

impl ProjectPackage {
    fn new(project: Arc<CargoProject>, pkg: Package) -> ProjectPackage {
        let root_directory = pkg.root_directory();
        ProjectPackage {
            project,
            pkg,
            root_directory,
        }
    }
}

enum NodeState {
    Done(DoneIdx),
    Processing,
}

struct DoneState {
    lib_crate: Option<CrateIdx>,
    non_library_crates: Vec<CrateIdx>,
    pkgs: FxHashSet<Package>,
}

#[derive(Debug)]
struct CyclicGraphError {
    stack: Vec<String>,
}

impl CyclicGraphError {
    fn new(crate_name: &str) -> CyclicGraphError {
        CyclicGraphError {
            stack: vec![crate_name.to_owned()],
        }
    }

    fn push_crate(&mut self, crate_name: &str) {
        self.stack.push(crate_name.to_owned());
    }
}

impl fmt::Display for CyclicGraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Cyclic graph detected (")?;
        for (i, name) in self.stack.iter().rev().enumerate() {
            if i > 0 {
                f.write_str(" -> ")?;
            }
            f.write_str(name)?;
        }
        f.write_str(")")
    }
}

impl std::error::Error for CyclicGraphError {}
