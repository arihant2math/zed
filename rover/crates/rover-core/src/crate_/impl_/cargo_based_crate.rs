//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/crate/impl/CargoBasedCrate.kt

use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock, Weak};

use indexmap::IndexSet;
use parking_lot::RwLock;
use rover_base::ids::FileId;
use rover_base::user_data::UserDataMap;
use rover_base::vfs::{Vfs, VfsPath};
use rover_cargo::cargo::CfgOptions;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::workspace::{
    CargoWorkspace, Edition, FeatureState, LibKind, PackageOrigin, ProcMacroArtifact, Target,
    TargetKind,
};
use rover_db::RoverDb;
use rustc_hash::FxHashMap;

use crate::crate_::{Crate, CratePersistentId, CrateRef, Dependency};
use crate::psi::rs_file::RsFile;

/// A crate of a Cargo target.
///
/// Equality and hashing are based on [`CargoBasedCrate::cargo_target`] and
/// [`CargoBasedCrate::id`] because equality of these fields guarantees equality of the others.
pub struct CargoBasedCrate {
    cargo_project: Arc<CargoProject>,
    cargo_target: Target,
    dependencies: Vec<Dependency>,
    flat_dependencies: IndexSet<CrateRef>,
    proc_macro_artifact: Option<ProcMacroArtifact>,
    features: FxHashMap<String, FeatureState>,
    // Fields rather than delegates to `cargo_target` because a crate must be immutable.
    root_mod_file: Option<FileId>,
    id: Option<CratePersistentId>,
    out_dir: Option<FileId>,
    /// Dependent crates register themselves here once they are created. Weak, so that the
    /// crate graph has no reference cycles.
    reverse_dependencies: RwLock<Vec<Weak<CargoBasedCrate>>>,
    /// See the docs of [`crate::crate_::CrateGraphService`]. Weak because the dependencies
    /// depend on this crate.
    cyclic_dev_deps: OnceLock<Vec<(String, Weak<CargoBasedCrate>)>>,
    user_data: UserDataMap,
}

impl CargoBasedCrate {
    /// The crate of `cargo_target`. `features` are the features of the package of the target
    /// (several packages can be merged into one crate, see
    /// [`crate::crate_::CrateGraphService`]).
    pub fn new(
        vfs: &Vfs,
        cargo_project: Arc<CargoProject>,
        cargo_target: Target,
        dependencies: Vec<Dependency>,
        flat_dependencies: IndexSet<CrateRef>,
        proc_macro_artifact: Option<ProcMacroArtifact>,
        features: FxHashMap<String, FeatureState>,
    ) -> CargoBasedCrate {
        let root_mod_file = existing_file(vfs, &cargo_target.crate_root());
        let out_dir = cargo_target
            .pkg()
            .out_dir()
            .and_then(|out_dir| existing_file(vfs, &out_dir));
        CargoBasedCrate {
            cargo_project,
            cargo_target,
            dependencies,
            flat_dependencies,
            proc_macro_artifact,
            features,
            root_mod_file,
            id: root_mod_file.map(|file| CratePersistentId(file.raw())),
            out_dir,
            reverse_dependencies: RwLock::new(Vec::new()),
            cyclic_dev_deps: OnceLock::new(),
            user_data: UserDataMap::new(),
        }
    }

    /// Registers `dependent`, a crate that has this crate among its
    /// [`Crate::dependencies`].
    pub fn add_reverse_dependency(&self, dependent: &Arc<CargoBasedCrate>) {
        self.reverse_dependencies
            .write()
            .push(Arc::downgrade(dependent));
    }

    /// The `[dev-dependencies]` that depend on this crate, see the docs of
    /// [`crate::crate_::CrateGraphService`].
    pub fn cyclic_dev_deps(&self) -> Vec<Dependency> {
        let Some(deps) = self.cyclic_dev_deps.get() else {
            return Vec::new();
        };
        deps.iter()
            .filter_map(|(norm_name, crate_)| {
                let crate_: CrateRef = crate_.upgrade()?;
                Some(Dependency::new(norm_name.clone(), crate_))
            })
            .collect()
    }

    /// Sets [`CargoBasedCrate::cyclic_dev_deps`]; they can only be known once the dependencies
    /// are created, after this crate.
    pub fn set_cyclic_dev_deps(&self, deps: &[(String, Arc<CargoBasedCrate>)]) {
        let deps = deps
            .iter()
            .map(|(norm_name, crate_)| (norm_name.clone(), Arc::downgrade(crate_)))
            .collect();
        if self.cyclic_dev_deps.set(deps).is_err() {
            tracing::error!("cyclic dev-dependencies of `{self}` are set twice");
        }
    }
}

impl Crate for CargoBasedCrate {
    fn id(&self) -> Option<CratePersistentId> {
        self.id
    }

    fn edition(&self) -> Edition {
        self.cargo_target.edition()
    }

    fn cargo_project(&self) -> Option<Arc<CargoProject>> {
        Some(self.cargo_project.clone())
    }

    fn cargo_workspace(&self) -> Option<CargoWorkspace> {
        Some(self.cargo_target.pkg().workspace().clone())
    }

    fn cargo_target(&self) -> Option<Target> {
        Some(self.cargo_target.clone())
    }

    fn kind(&self) -> &TargetKind {
        self.cargo_target.kind()
    }

    fn origin(&self) -> PackageOrigin {
        self.cargo_target.pkg().origin()
    }

    fn cfg_options(&self) -> &CfgOptions {
        self.cargo_target.cfg_options()
    }

    fn features(&self) -> &FxHashMap<String, FeatureState> {
        &self.features
    }

    fn evaluate_unknown_cfg_to_false(&self) -> bool {
        let pkg = self.cargo_target.pkg();
        self.origin() == PackageOrigin::Stdlib
            // The build script (`build.rs`) is evaluated
            || pkg.cfg_options().is_some()
            || !pkg.has_custom_build_script()
    }

    fn env(&self) -> &FxHashMap<String, String> {
        self.cargo_target.pkg().env()
    }

    fn out_dir(&self) -> Option<FileId> {
        self.out_dir
    }

    fn dependencies(&self) -> &[Dependency] {
        &self.dependencies
    }

    fn flat_dependencies(&self) -> &IndexSet<CrateRef> {
        &self.flat_dependencies
    }

    fn reverse_dependencies(&self) -> Vec<CrateRef> {
        self.reverse_dependencies
            .read()
            .iter()
            .filter_map(|it| it.upgrade().map(|it| it as CrateRef))
            .collect()
    }

    fn dependencies_with_cyclic(&self) -> Vec<Dependency> {
        let mut deps = self.dependencies.clone();
        deps.extend(self.cyclic_dev_deps());
        deps
    }

    fn has_cyclic_dev_dependencies(&self) -> bool {
        self.cyclic_dev_deps
            .get()
            .is_some_and(|deps| !deps.is_empty())
    }

    fn root_mod_file(&self) -> Option<FileId> {
        self.root_mod_file
    }

    fn root_mod(&self, db: &RoverDb) -> Option<RsFile> {
        RsFile::from_file_id(db, self.root_mod_file?)
    }

    fn are_doctests_enabled(&self) -> bool {
        self.cargo_target.doctest() && is_doctestable(&self.cargo_target)
    }

    fn presentable_name(&self) -> String {
        self.cargo_target.name().to_owned()
    }

    fn norm_name(&self) -> String {
        self.cargo_target.norm_name()
    }

    fn proc_macro_artifact(&self) -> Option<ProcMacroArtifact> {
        self.proc_macro_artifact.clone()
    }

    fn user_data(&self) -> &UserDataMap {
        &self.user_data
    }
}

impl PartialEq for CargoBasedCrate {
    fn eq(&self, other: &CargoBasedCrate) -> bool {
        self.cargo_target == other.cargo_target && self.id == other.id
    }
}

impl Eq for CargoBasedCrate {}

impl Hash for CargoBasedCrate {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.cargo_target.hash(state);
        self.id.hash(state);
    }
}

impl fmt::Display for CargoBasedCrate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}({})", self.cargo_target.name(), self.kind().name())
    }
}

impl fmt::Debug for CargoBasedCrate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

fn existing_file(vfs: &Vfs, path: &VfsPath) -> Option<FileId> {
    vfs.file_id(path).filter(|&file| vfs.exists(file))
}

// See https://github.com/rust-lang/cargo/blob/5a0c31d81/src/cargo/core/manifest.rs#L775
fn is_doctestable(target: &Target) -> bool {
    let TargetKind::Lib(kinds) = target.kind() else {
        return false;
    };
    kinds.contains(LibKind::Lib)
        || kinds.contains(LibKind::Rlib)
        || kinds.contains(LibKind::ProcMacro)
}
