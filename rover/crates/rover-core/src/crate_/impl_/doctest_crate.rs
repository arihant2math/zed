//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/crate/impl/DoctestCrate.kt

use std::fmt;
use std::sync::Arc;

use indexmap::IndexSet;
use rover_base::ids::FileId;
use rover_base::user_data::UserDataMap;
use rover_cargo::cargo::CfgOptions;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::workspace::{
    CargoWorkspace, Edition, FeatureState, PackageOrigin, ProcMacroArtifact, Target, TargetKind,
};
use rover_db::RoverDb;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::crate_::impl_::util::{EMPTY_ENV, TEST_TARGET_KIND, UtilExt};
use crate::crate_::{Crate, CrateGraphServiceExt, CratePersistentId, CrateRef, Dependency};
use crate::psi::rs_file::RsFile;
use crate::resolve2::DefMapService;

/// The crate of a doctest injected into a documentation comment of `parent_crate`.
pub struct DoctestCrate {
    parent_crate: CrateRef,
    root_mod: RsFile,
    dependencies: Vec<Dependency>,
    flat_dependencies: IndexSet<CrateRef>,
    id: CratePersistentId,
    user_data: UserDataMap,
}

impl DoctestCrate {
    pub fn new(
        parent_crate: CrateRef,
        root_mod: RsFile,
        dependencies: Vec<Dependency>,
    ) -> DoctestCrate {
        let flat_dependencies = dependencies.flatten_top_sorted_deps();
        DoctestCrate {
            parent_crate,
            root_mod,
            dependencies,
            flat_dependencies,
            id: DefMapService::get_next_non_cargo_crate_id(),
            user_data: UserDataMap::new(),
        }
    }

    pub fn in_crate(db: &RoverDb, parent_crate: CrateRef, doctest_module: RsFile) -> DoctestCrate {
        if parent_crate.origin() != PackageOrigin::Stdlib {
            let mut dependencies = parent_crate.dependencies_with_cyclic();
            dependencies.push(Dependency::new(
                parent_crate.norm_name(),
                parent_crate.clone(),
            ));
            DoctestCrate::new(parent_crate, doctest_module, dependencies)
        } else {
            // A doctest located in the stdlib depends on all stdlib crates.
            let mut seen_names = FxHashSet::default();
            let std_crates = db
                .crate_graph()
                .top_sorted_crates(db)
                .iter()
                .filter(|it| it.origin() == PackageOrigin::Stdlib)
                .map(|it| Dependency::new(it.norm_name(), it.clone()))
                .filter(|dep| seen_names.insert(dep.norm_name.clone()))
                .collect();
            DoctestCrate::new(parent_crate, doctest_module, std_crates)
        }
    }

    pub fn parent_crate(&self) -> &CrateRef {
        &self.parent_crate
    }
}

impl Crate for DoctestCrate {
    fn id(&self) -> Option<CratePersistentId> {
        Some(self.id)
    }

    fn edition(&self) -> Edition {
        self.parent_crate.edition()
    }

    fn cargo_project(&self) -> Option<Arc<CargoProject>> {
        self.parent_crate.cargo_project()
    }

    fn cargo_workspace(&self) -> Option<CargoWorkspace> {
        self.parent_crate.cargo_workspace()
    }

    fn cargo_target(&self) -> Option<Target> {
        None
    }

    fn kind(&self) -> &TargetKind {
        &TEST_TARGET_KIND
    }

    fn origin(&self) -> PackageOrigin {
        self.parent_crate.origin()
    }

    /// Rustdoc compiles doctests for the target and with the `--cfg` flags of the crate they
    /// document, so `cfg(unix)` or `cfg(feature = "..")` evaluate as in the crate.
    fn cfg_options(&self) -> &CfgOptions {
        self.parent_crate.cfg_options()
    }

    fn features(&self) -> &FxHashMap<String, FeatureState> {
        self.parent_crate.features()
    }

    fn evaluate_unknown_cfg_to_false(&self) -> bool {
        self.parent_crate.evaluate_unknown_cfg_to_false()
    }

    fn env(&self) -> &FxHashMap<String, String> {
        &EMPTY_ENV
    }

    fn out_dir(&self) -> Option<FileId> {
        None
    }

    fn dependencies(&self) -> &[Dependency] {
        &self.dependencies
    }

    fn flat_dependencies(&self) -> &IndexSet<CrateRef> {
        &self.flat_dependencies
    }

    fn reverse_dependencies(&self) -> Vec<CrateRef> {
        Vec::new()
    }

    fn root_mod_file(&self) -> Option<FileId> {
        self.root_mod.file_id()
    }

    fn root_mod(&self, _db: &RoverDb) -> Option<RsFile> {
        Some(self.root_mod.clone())
    }

    fn are_doctests_enabled(&self) -> bool {
        false
    }

    fn presentable_name(&self) -> String {
        format!("{}-doctest", self.parent_crate.presentable_name())
    }

    fn norm_name(&self) -> String {
        format!("{}_doctest", self.parent_crate.norm_name())
    }

    fn proc_macro_artifact(&self) -> Option<ProcMacroArtifact> {
        None
    }

    fn user_data(&self) -> &UserDataMap {
        &self.user_data
    }
}

impl fmt::Display for DoctestCrate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.parent_crate.cargo_target() {
            Some(target) => write!(f, "Doctest in {}", target.name()),
            None => f.write_str("Doctest in null"),
        }
    }
}
