//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/CrateModificationTracker.kt

use rover_cargo::cargo::CfgOptions;
use rover_cargo::project::workspace::{Edition, FeatureState, ProcMacroArtifact};
use rover_db::RoverDb;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::crate_::{CratePersistentId, CrateRef};
use crate::macros::proc::proc_macro_application_service::ProcMacroApplicationService;
use crate::psi::rs_file::RsFile;
use crate::resolve2::crate_def_map::{CrateDefMap, FileId};
use crate::resolve2::def_map_service::DefMapHolder;

impl DefMapHolder {
    /// Calculates the new value of the `should_rebuild` field. Also clears `should_recheck` and
    /// `changed_files`.
    pub fn get_should_rebuild(&self, db: &RoverDb, crate_: &CrateRef) -> bool {
        todo!()
    }

    fn process_changed_files(
        &self,
        db: &RoverDb,
        crate_: &CrateRef,
        def_map: &CrateDefMap,
    ) -> bool {
        todo!()
    }
}

impl CrateDefMap {
    /// `None` if some file was deleted, so the def map should be rebuilt.
    fn get_all_changed_files(
        &self,
        db: &RoverDb,
        ignored_files: &FxHashSet<FileId>,
    ) -> Option<Vec<RsFile>> {
        todo!()
    }

    fn has_any_missed_file_created(&self, db: &RoverDb) -> bool {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateMetaData {
    pub name: String,
    pub edition: Edition,
    features: FxHashMap<String, FeatureState>,
    cfg_options: Option<CfgOptions>,
    pub env: FxHashMap<String, String>,
    dependencies: FxHashSet<CratePersistentId>,
    dependencies_names: FxHashSet<String>,
    pub proc_macro_artifact: Option<ProcMacroArtifact>,
    is_function_like_proc_macro_expansion_enabled: bool,
    is_derive_proc_macro_expansion_enabled: bool,
    is_attr_proc_macro_expansion_enabled: bool,
}

impl CrateMetaData {
    pub fn new(crate_: &CrateRef) -> CrateMetaData {
        CrateMetaData {
            name: crate_.norm_name(),
            edition: crate_.edition(),
            features: crate_.features().clone(),
            cfg_options: Some(crate_.cfg_options().clone()),
            env: crate_.env().clone(),
            dependencies: crate_
                .flat_dependencies()
                .iter()
                .filter_map(|it| it.id())
                .collect(),
            dependencies_names: crate_
                .dependencies()
                .iter()
                .map(|it| it.norm_name.clone())
                .collect(),
            proc_macro_artifact: crate_.proc_macro_artifact(),
            is_function_like_proc_macro_expansion_enabled:
                ProcMacroApplicationService::is_function_like_enabled(),
            is_derive_proc_macro_expansion_enabled: ProcMacroApplicationService::is_derive_enabled(
            ),
            is_attr_proc_macro_expansion_enabled: ProcMacroApplicationService::is_attr_enabled(),
        }
    }
}

pub fn is_crate_changed(db: &RoverDb, crate_: &CrateRef, def_map: &CrateDefMap) -> bool {
    todo!()
}
