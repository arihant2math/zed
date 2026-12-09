//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/crate/impl/FakeCrate.kt

use std::fmt;
use std::sync::{Arc, LazyLock};

use indexmap::IndexSet;
use rover_base::ids::FileId;
use rover_base::user_data::UserDataMap;
use rover_cargo::cargo::CfgOptions;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::workspace::{
    CargoWorkspace, Edition, FeatureState, PackageOrigin, ProcMacroArtifact, Target, TargetKind,
};
use rover_db::RoverDb;
use rustc_hash::FxHashMap;

use crate::crate_::impl_::util::{
    EMPTY_CFG_OPTIONS, EMPTY_ENV, EMPTY_FEATURES, TEST_TARGET_KIND, UtilExt,
};
use crate::crate_::{Crate, CratePersistentId, CrateRef, Dependency};
use crate::psi::rs_file::RsFile;

/// A crate that does not come from the project model. All fake crates share the same
/// defaults: no Cargo target, no cfg options, no features, workspace origin and the default
/// edition.
pub trait FakeCrate: Crate {}

/// Fake crate for an [`RsFile`] outside of the module tree.
pub struct FakeDetachedCrate {
    root_mod: RsFile,
    id: CratePersistentId,
    dependencies: Vec<Dependency>,
    flat_dependencies: IndexSet<CrateRef>,
    presentable_name: String,
    user_data: UserDataMap,
}

impl FakeDetachedCrate {
    pub fn new(
        db: &RoverDb,
        root_mod: RsFile,
        id: CratePersistentId,
        dependencies: Vec<Dependency>,
    ) -> FakeDetachedCrate {
        let flat_dependencies = dependencies.flatten_top_sorted_deps();
        let presentable_name = match root_mod.path(db) {
            Some(path) => format!("Fake for {path}"),
            None => "Fake for null".to_owned(),
        };
        FakeDetachedCrate {
            root_mod,
            id,
            dependencies,
            flat_dependencies,
            presentable_name,
            user_data: UserDataMap::new(),
        }
    }
}

impl Crate for FakeDetachedCrate {
    fn id(&self) -> Option<CratePersistentId> {
        Some(self.id)
    }

    fn edition(&self) -> Edition {
        Edition::default()
    }

    fn cargo_project(&self) -> Option<Arc<CargoProject>> {
        None
    }

    fn cargo_workspace(&self) -> Option<CargoWorkspace> {
        None
    }

    fn cargo_target(&self) -> Option<Target> {
        None
    }

    fn kind(&self) -> &TargetKind {
        &TEST_TARGET_KIND
    }

    fn origin(&self) -> PackageOrigin {
        PackageOrigin::Workspace
    }

    fn cfg_options(&self) -> &CfgOptions {
        &EMPTY_CFG_OPTIONS
    }

    fn features(&self) -> &FxHashMap<String, FeatureState> {
        &EMPTY_FEATURES
    }

    fn evaluate_unknown_cfg_to_false(&self) -> bool {
        true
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
        self.presentable_name.clone()
    }

    fn norm_name(&self) -> String {
        FAKE_NORM_NAME.to_owned()
    }

    fn proc_macro_artifact(&self) -> Option<ProcMacroArtifact> {
        None
    }

    fn user_data(&self) -> &UserDataMap {
        &self.user_data
    }

    fn is_fake(&self) -> bool {
        true
    }
}

impl FakeCrate for FakeDetachedCrate {}

impl fmt::Display for FakeDetachedCrate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.presentable_name)
    }
}

/// Fake crate for cases when something is very wrong.
#[derive(Default)]
pub struct FakeInvalidCrate {
    user_data: UserDataMap,
}

impl FakeInvalidCrate {
    pub fn new() -> FakeInvalidCrate {
        FakeInvalidCrate::default()
    }
}

impl Crate for FakeInvalidCrate {
    fn id(&self) -> Option<CratePersistentId> {
        None
    }

    fn edition(&self) -> Edition {
        Edition::default()
    }

    fn cargo_project(&self) -> Option<Arc<CargoProject>> {
        None
    }

    fn cargo_workspace(&self) -> Option<CargoWorkspace> {
        None
    }

    fn cargo_target(&self) -> Option<Target> {
        None
    }

    fn kind(&self) -> &TargetKind {
        &TEST_TARGET_KIND
    }

    fn origin(&self) -> PackageOrigin {
        PackageOrigin::Workspace
    }

    fn cfg_options(&self) -> &CfgOptions {
        &EMPTY_CFG_OPTIONS
    }

    fn features(&self) -> &FxHashMap<String, FeatureState> {
        &EMPTY_FEATURES
    }

    fn evaluate_unknown_cfg_to_false(&self) -> bool {
        true
    }

    fn env(&self) -> &FxHashMap<String, String> {
        &EMPTY_ENV
    }

    fn out_dir(&self) -> Option<FileId> {
        None
    }

    fn dependencies(&self) -> &[Dependency] {
        &[]
    }

    fn flat_dependencies(&self) -> &IndexSet<CrateRef> {
        &EMPTY_FLAT_DEPENDENCIES
    }

    fn reverse_dependencies(&self) -> Vec<CrateRef> {
        Vec::new()
    }

    fn root_mod_file(&self) -> Option<FileId> {
        None
    }

    fn root_mod(&self, _db: &RoverDb) -> Option<RsFile> {
        None
    }

    fn are_doctests_enabled(&self) -> bool {
        false
    }

    fn presentable_name(&self) -> String {
        "Fake".to_owned()
    }

    fn norm_name(&self) -> String {
        FAKE_NORM_NAME.to_owned()
    }

    fn proc_macro_artifact(&self) -> Option<ProcMacroArtifact> {
        None
    }

    fn user_data(&self) -> &UserDataMap {
        &self.user_data
    }

    fn is_fake(&self) -> bool {
        true
    }
}

impl FakeCrate for FakeInvalidCrate {}

impl fmt::Display for FakeInvalidCrate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Fake")
    }
}

const FAKE_NORM_NAME: &str = "__fake__";

static EMPTY_FLAT_DEPENDENCIES: LazyLock<IndexSet<CrateRef>> = LazyLock::new(IndexSet::new);
