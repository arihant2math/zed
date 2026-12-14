//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/CrateModificationTracker.kt

use indexmap::IndexMap;
use rover_base::cancel::check_canceled_current;
use rover_base::stdext::HashCode;
use rover_base::vfs::VfsPath;
use rover_cargo::cargo::CfgOptions;
use rover_cargo::project::workspace::{Edition, FeatureState, PackageOrigin, ProcMacroArtifact};
use rover_db::RoverDb;
use rover_db::index::SourceRootKind;
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::Arc;

use crate::crate_::{CratePersistentId, CrateRef};
use crate::macros::FunctionLikeMacroExpander;
use crate::macros::errors::MacroExpansionError;
use crate::macros::expanded_macro_storage::MACRO_STORAGE_VERSION;
use crate::macros::expansion_dependencies::with_call_site;
use crate::macros::macro_expander::MacroExpander;
use crate::macros::proc::is_server_process_alive;
use crate::macros::proc::proc_macro_application_service::ProcMacroApplicationService;
use crate::macros::rs_macro_call_data::RsMacroCallData;
use crate::macros::shared_cache::MacroExpansionSharedCache;
use crate::psi::RsProcMacroKind;
use crate::psi::rs_file::RsFile;
use crate::resolve2::crate_def_map::{CrateDefMap, FileId, MacroIndex};
use crate::resolve2::def_collector::{
    MacroDefInfo, ProcMacroCallInfo, ProcMacroCallInfoAttrInfo, build_expansion_stub, macro_data,
    proc_macro_call_site,
};
use crate::resolve2::def_map_service::DefMapHolder;
use crate::resolve2::file_modification_tracker::{
    FileChange, FileModificationTrackerExt, expansion_items_hash, file_change,
};
use crate::resolve2::mod_collector_base::ProcMacroCallLight;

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
            match file_change(db, &file, def_map, crate_) {
                FileChange::Unchanged => {}
                FileChange::ProcMacroBodies { hash, calls } => {
                    if !update_proc_macro_call_bodies(db, crate_, def_map, &calls) {
                        return true;
                    }
                    if let Some(file_info) = def_map.file_infos.write().get_mut(&file_id) {
                        file_info.hash = hash;
                        file_info.modification_stamp = file.modification_stamp_for_resolve(db);
                    }
                }
                FileChange::Changed => return true,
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

/// An expanded attribute or derive macro call of an item of a file (see
/// [`CrateDefMap::proc_macro_calls`]): when only the body of the item changes, its expansions
/// are made again, and the def map stays as it is if they have the same items.
pub struct ProcMacroCallRecord {
    /// The call without its body.
    call: ProcMacroCallInfo,
    body_hash: HashCode,
    pub(crate) expansions: Vec<RecordedExpansion>,
}

impl ProcMacroCallRecord {
    pub(crate) fn new(call: ProcMacroCallInfo, body_hash: HashCode) -> ProcMacroCallRecord {
        ProcMacroCallRecord {
            call,
            body_hash,
            expansions: Vec::new(),
        }
    }
}

/// The expansion of the attribute macro `attr` of a [`ProcMacroCallRecord`], or of its derive
/// macro `attr` at `derive_index`.
#[derive(Clone)]
pub struct RecordedExpansion {
    pub(crate) attr: ProcMacroCallInfoAttrInfo,
    pub(crate) derive_index: i32,
    pub(crate) mix_hash: HashCode,
}

/// Updates the expansions of the proc macro calls of a file after a change of their bodies
/// alone (see [`FileChange::ProcMacroBodies`]). Returns `false` if the def map has to be
/// rebuilt: an expansion has other items than before, or this can't be told.
fn update_proc_macro_call_bodies(
    db: &RoverDb,
    crate_: &CrateRef,
    def_map: &CrateDefMap,
    calls: &[(MacroIndex, ProcMacroCallLight)],
) -> bool {
    let cache = MacroExpansionSharedCache::<MacroExpansionError>::get_instance(db);
    let mut updates = Vec::new();
    {
        let records = def_map.proc_macro_calls.read();
        for (macro_index, light) in calls {
            let Some(record) = records.get(macro_index) else {
                // The def map does not depend on the body of a call it has not expanded
                continue;
            };
            let Some(body_hash) = light.body_hash else {
                return false;
            };
            if record.body_hash == body_hash {
                continue;
            }
            let call = record.call.with_body_of(light);
            let mut expansions = Vec::with_capacity(record.expansions.len());
            let mut renamed = Vec::new();
            for expansion in &record.expansions {
                check_canceled_current();
                let Some((expansion, new_name)) =
                    updated_expansion(db, crate_, def_map, &records, &cache, &call, expansion)
                else {
                    return false;
                };
                renamed.extend(new_name.map(|index| (index, expansion.mix_hash)));
                expansions.push(expansion);
            }
            let record = ProcMacroCallRecord {
                call: call.without_body(),
                body_hash,
                expansions,
            };
            updates.push((macro_index.clone(), record, renamed));
        }
    }
    if updates.is_empty() {
        return true;
    }
    for (macro_index, record, renamed) in updates {
        for (expansion_index, mix_hash) in renamed {
            rename_expansion(def_map, &expansion_index, mix_hash);
        }
        def_map.proc_macro_calls.write().insert(macro_index, record);
    }
    def_map.bump_expansions_stamp();
    true
}

/// The expansion `old` of `call` made again for the new body of `call`, and the macro index of
/// the expansion if its name has to change. `None` if the def map has to be rebuilt.
fn updated_expansion(
    db: &RoverDb,
    crate_: &CrateRef,
    def_map: &CrateDefMap,
    records: &FxHashMap<MacroIndex, ProcMacroCallRecord>,
    cache: &MacroExpansionSharedCache<MacroExpansionError>,
    call: &ProcMacroCallInfo,
    old: &RecordedExpansion,
) -> Option<(RecordedExpansion, Option<MacroIndex>)> {
    let def = MacroDefInfo::Proc(old.attr.resolved.clone()?);
    let prepared = call.into_macro_call_info(db, crate_, &old.attr, old.derive_index)?;
    let (def_data, call_data, mix_hash) = macro_data(db, def_map, crate_, &prepared, &def)?;
    let updated = RecordedExpansion {
        mix_hash,
        ..old.clone()
    };
    if mix_hash == old.mix_hash {
        return Some((updated, None));
    }
    if !def_map
        .macro_call_to_expansion_name
        .read()
        .contains_key(&prepared.macro_index)
    {
        return None;
    }
    if old.attr.proc_macro_kind() == RsProcMacroKind::Attribute
        && !is_library_state_kept(records, cache, &old.attr)
    {
        return None;
    }
    let old_items = cached_expansion_items_hash(db, crate_, cache, old.mix_hash)?;
    let expander = FunctionLikeMacroExpander::for_crate(db, crate_);
    let expansion = with_call_site(proc_macro_call_site(db, &prepared), || {
        cache.create_expansion_stub(
            mix_hash,
            || expander.expand_macro_as_text_with_err(db, &def_data.data, &call_data.data),
            |text| build_expansion_stub(db, text),
        )
    });
    let new_items = match expansion {
        Ok((stub, _)) => Some(expansion_items_hash(db, crate_, &*stub?)?),
        Err(_) => None,
    };
    if new_items != old_items {
        return None;
    }
    if let Some(dependencies) = cache.dependencies(mix_hash) {
        let tracked_files = def_map.tracked_files.read();
        // New tracked files must be registered in `DefMapService` by a rebuild
        if !dependencies
            .files()
            .all(|file| tracked_files.contains(&VfsPath::new_local(file)))
        {
            return None;
        }
    }
    Some((updated, Some(prepared.macro_index)))
}

/// Whether the processes that expanded the attribute macro calls of the proc macro library of
/// `attr` are alive. Procedural macros may keep state between invocations, which a new process
/// gets only when all calls of the library are expanded again by a rebuild (see
/// `DefCollector::invalidate_stateful_expansions`).
fn is_library_state_kept(
    records: &FxHashMap<MacroIndex, ProcMacroCallRecord>,
    cache: &MacroExpansionSharedCache<MacroExpansionError>,
    attr: &ProcMacroCallInfoAttrInfo,
) -> bool {
    let library = |attr: &ProcMacroCallInfoAttrInfo| {
        attr.resolved
            .as_ref()
            .and_then(|def| def.proc_macro_artifact.as_ref())
            .map(|artifact| artifact.path.clone())
    };
    let Some(library_path) = library(attr) else {
        return true;
    };
    records
        .values()
        .flat_map(|record| &record.expansions)
        .filter(|expansion| {
            expansion.attr.proc_macro_kind() == RsProcMacroKind::Attribute
                && library(&expansion.attr).as_ref() == Some(&library_path)
        })
        .all(|expansion| {
            cache
                .dependencies(expansion.mix_hash)
                .and_then(|it| it.server_process())
                .is_some_and(is_server_process_alive)
        })
}

/// The items hash of the cached expansion with `mix_hash`, `Some(None)` if the expansion failed,
/// `None` if it is not cached.
fn cached_expansion_items_hash(
    db: &RoverDb,
    crate_: &CrateRef,
    cache: &MacroExpansionSharedCache<MacroExpansionError>,
    mix_hash: HashCode,
) -> Option<Option<HashCode>> {
    match cache.get_expansion_if_cached(mix_hash)? {
        Ok(expansion) => {
            let stub =
                cache.cached_build_stub(mix_hash, || build_expansion_stub(db, &expansion.text))?;
            Some(Some(expansion_items_hash(db, crate_, &stub)?))
        }
        Err(_) => Some(None),
    }
}

/// Names the expansion of the macro call `macro_index` after its new `mix_hash`, as
/// `DefCollector::record_expansion_file_name` does.
fn rename_expansion(def_map: &CrateDefMap, macro_index: &MacroIndex, mix_hash: HashCode) {
    let Some(old_name) = def_map
        .macro_call_to_expansion_name
        .read()
        .get(macro_index)
        .cloned()
    else {
        return;
    };
    let name: Arc<str> = {
        let mut calls = def_map.expansion_name_to_macro_call.write();
        let Some(info) = calls.remove(&old_name) else {
            return;
        };
        let mut order = 1;
        let name = loop {
            let name = format!("{mix_hash}_{order}_{MACRO_STORAGE_VERSION}.rs");
            if !calls.contains_key(name.as_str()) {
                break Arc::<str>::from(name);
            }
            order += 1;
        };
        calls.insert(name.clone(), info);
        name
    };
    def_map
        .macro_call_to_expansion_name
        .write()
        .insert(macro_index.clone(), name);
}
