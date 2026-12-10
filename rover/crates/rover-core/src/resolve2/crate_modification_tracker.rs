//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/CrateModificationTracker.kt

use indexmap::IndexMap;
use rover_base::cancel::check_canceled_current;
use rover_cargo::cargo::CfgOptions;
use rover_cargo::project::workspace::{Edition, FeatureState, PackageOrigin, ProcMacroArtifact};
use rover_db::RoverDb;
use rover_db::index::SourceRootKind;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::crate_::{CratePersistentId, CrateRef};
use crate::macros::proc::proc_macro_application_service::ProcMacroApplicationService;
use crate::macros::rs_macro_call_data::RsMacroCallData;
use crate::psi::rs_file::RsFile;
use crate::resolve2::crate_def_map::{CrateDefMap, FileId};
use crate::resolve2::def_map_service::DefMapHolder;
use crate::resolve2::file_modification_tracker::{FileModificationTrackerExt, is_file_changed};

impl DefMapHolder {
    /// Calculates the new value of the `should_rebuild` field. Also clears `should_recheck` and
    /// `changed_files`.
    pub fn get_should_rebuild(&self, db: &RoverDb, crate_: &CrateRef) -> bool {
        if self.should_rebuild() {
            return true;
        }
        if !self.should_recheck() && self.changed_files.lock().is_empty() {
            return false;
        }
        // If `should_rebuild == false` then `def_map` was built at least once. If `def_map` is
        // `None` then `crate_` is weird (e.g. with `None` `id` or `root_mod`) and can be ignored.
        let Some(def_map) = self.def_map() else {
            return false;
        };

        // We could just add all crate files to `changed_files` if `should_recheck`, but getting
        // all crate files can be slow.
        let changed_files_copy = if self.should_recheck() {
            self.changed_files.lock().clone()
        } else {
            FxHashSet::default()
        };
        if self.process_changed_files(db, crate_, &def_map) {
            return true;
        }

        if self.should_recheck() {
            if is_crate_changed(db, crate_, &def_map) {
                return true;
            }
            let Some(all_changed_files) = def_map.get_all_changed_files(db, &changed_files_copy)
            else {
                return true;
            };
            self.changed_files
                .lock()
                .extend(all_changed_files.iter().filter_map(RsFile::file_id));
            self.set_should_recheck(false);

            if self.process_changed_files(db, crate_, &def_map) {
                return true;
            }
        }
        false
    }

    fn process_changed_files(
        &self,
        db: &RoverDb,
        crate_: &CrateRef,
        def_map: &CrateDefMap,
    ) -> bool {
        // Files are removed one by one in order not to lose progress if `is_file_changed` is
        // cancelled.
        let files: Vec<FileId> = self.changed_files.lock().iter().copied().collect();
        for file_id in files {
            check_canceled_current();
            let Some(file) = RsFile::from_file_id(db, file_id) else {
                return true;
            };
            if is_file_changed(db, &file, def_map, crate_) {
                return true;
            }
            self.changed_files.lock().remove(&file_id);
        }
        false
    }
}

impl CrateDefMap {
    /// `None` if some file was deleted, so the def map should be rebuilt.
    fn get_all_changed_files(
        &self,
        db: &RoverDb,
        ignored_files: &FxHashSet<FileId>,
    ) -> Option<Vec<RsFile>> {
        let stamps: Vec<(FileId, u64)> = self
            .file_infos
            .read()
            .iter()
            .map(|(&file_id, file_info)| (file_id, file_info.modification_stamp))
            .collect();
        let mut changed = Vec::new();
        for (file_id, stamp) in stamps {
            // The file was deleted, so the def map should be rebuilt.
            let file = RsFile::from_file_id(db, file_id)?;
            if !ignored_files.contains(&file_id) && file.modification_stamp_for_resolve(db) != stamp
            {
                changed.push(file);
            }
        }
        Some(changed)
    }

    pub(crate) fn has_any_missed_file_created(&self, db: &RoverDb) -> bool {
        let vfs = db.vfs();
        self.missed_files.read().iter().any(|path| {
            vfs.find_file(path)
                .is_some_and(|file| RsFile::from_file_id(db, file.file_id()).is_some())
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateMetaData {
    pub name: String,
    pub edition: Edition,
    /// Macro calls in the test code of non-workspace crates are not expanded.
    pub origin: PackageOrigin,
    features: FxHashMap<String, FeatureState>,
    cfg_options: Option<CfgOptions>,
    /// The compile-time environment of proc macros, see [`RsMacroCallData::package_env`].
    pub env: IndexMap<String, String>,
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
            origin: crate_.origin(),
            features: crate_.features().clone(),
            cfg_options: Some(crate_.cfg_options().clone()),
            env: match crate_.cargo_target() {
                Some(target) => RsMacroCallData::package_env(target.pkg()),
                None => {
                    let mut env: IndexMap<String, String> = crate_
                        .env()
                        .iter()
                        .map(|(key, value)| (key.clone(), value.clone()))
                        .collect();
                    env.sort_keys();
                    env
                }
            },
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
    check_canceled_current();

    let Some(crate_root_file) = crate_.root_mod_file() else {
        return false;
    };
    debug_assert!(
        db.source_root(crate_root_file) != SourceRootKind::MacroExpansion,
        "is_crate_changed should not be called for crates which are not indexed"
    );

    def_map.meta_data != CrateMetaData::new(crate_) || def_map.has_any_missed_file_created(db)
}
