use std::sync::{Arc, LazyLock};

use parking_lot::Mutex;
use rover_base::ids::FileId;
use rover_base::openapiext::is_unit_test_mode;
use rover_base::stdext::HashCode;
use rover_base::vfs::InternedPaths;
use rover_cargo::project::workspace::{PackageOrigin, TargetKind};
use rover_db::RoverDb;
use rover_db::stubs::StubTree;
use rustc_hash::FxHashMap;

use crate::crate_::{CratePersistentId, CrateRef};
use crate::macros::errors::MacroExpansionError;
use crate::macros::macro_expansion_manager::{MacroExpansionMode, macro_expansion_manager};
use crate::macros::shared_cache::{
    ExpansionResultOk, MacroExpansionSharedCache, extract_mix_hash_from_expansion_name,
};
use crate::resolve2::crate_def_map::CrateDefMap;
use crate::resolve2::crate_modification_tracker::CrateMetaData;

/// The number of def maps kept per crate id, for databases with different versions of a crate.
const MAX_DEF_MAPS_PER_CRATE: usize = 4;

static SHARED_DEF_MAPS: LazyLock<SharedDefMaps> = LazyLock::new(SharedDefMaps::default);

/// The def maps of library crates, shared by all databases.
///
/// A database opening a project reuses the def map another database built for a crate with the
/// same files, metadata, macro expansion mode and dependency def maps, together with the
/// expansions the def map refers to, instead of collecting the crate again.
#[derive(Default)]
pub struct SharedDefMaps {
    entries: Mutex<FxHashMap<CratePersistentId, Vec<Arc<SharedDefMap>>>>,
}

struct SharedDefMap {
    def_map: Arc<CrateDefMap>,
    crate_: CrateFingerprint,
    expansion_mode: MacroExpansionMode,
    /// The paths of the files interned when the def map was built, indexed by their ids.
    vfs_paths: InternedPaths,
    files: Vec<(FileId, Arc<str>)>,
    expansions: Vec<(
        HashCode,
        Arc<ExpansionResultOk>,
        Option<Option<Arc<StubTree>>>,
    )>,
}

/// The properties of a crate a def map depends on besides [`CrateMetaData`].
#[derive(PartialEq, Eq)]
struct CrateFingerprint {
    root_mod_file: Option<FileId>,
    origin: PackageOrigin,
    kind: TargetKind,
    evaluate_unknown_cfg_to_false: bool,
    out_dir: Option<FileId>,
    dependencies: Vec<(String, Option<CratePersistentId>, PackageOrigin)>,
}

impl CrateFingerprint {
    fn new(crate_: &CrateRef) -> CrateFingerprint {
        CrateFingerprint {
            root_mod_file: crate_.root_mod_file(),
            origin: crate_.origin(),
            kind: crate_.kind().clone(),
            evaluate_unknown_cfg_to_false: crate_.evaluate_unknown_cfg_to_false(),
            out_dir: crate_.out_dir(),
            dependencies: crate_
                .dependencies()
                .iter()
                .map(|it| (it.norm_name.clone(), it.crate_.id(), it.crate_.origin()))
                .collect(),
        }
    }
}

impl SharedDefMaps {
    pub fn get() -> &'static SharedDefMaps {
        &SHARED_DEF_MAPS
    }

    /// Whether def maps of `crate_` are shared. Workspace crates change too often, and only the
    /// test harness runs several databases in one process.
    pub fn is_shared(crate_: &CrateRef) -> bool {
        is_unit_test_mode() && crate_.id().is_some() && crate_.origin() != PackageOrigin::Workspace
    }

    /// A def map of `crate_` built by any database that is valid in `db`, given the def maps
    /// of the dependencies of `crate_` in `db`. The expansions of its macro calls are added to
    /// the expansion cache of `db`.
    pub fn find(
        &self,
        db: &RoverDb,
        crate_: &CrateRef,
        all_dependencies_def_maps: &FxHashMap<CrateRef, Arc<CrateDefMap>>,
    ) -> Option<Arc<CrateDefMap>> {
        if !SharedDefMaps::is_shared(crate_) {
            return None;
        }
        let candidates = self.entries.lock().get(&crate_.id()?)?.clone();
        let fingerprint = CrateFingerprint::new(crate_);
        let expansion_mode = macro_expansion_manager(db).macro_expansion_mode(db);
        let meta_data = CrateMetaData::new(crate_);
        let entry = candidates.into_iter().find(|entry| {
            entry.crate_ == fingerprint
                && entry.expansion_mode == expansion_mode
                && entry.def_map.meta_data == meta_data
                && has_same_dependencies(&entry.def_map, all_dependencies_def_maps)
                && entry.has_same_files(db)
        })?;
        let cache = MacroExpansionSharedCache::<MacroExpansionError>::get_instance(db);
        for (hash, expansion, stub) in &entry.expansions {
            cache.insert_expansion_and_stub(*hash, expansion.clone(), stub.clone());
        }
        Some(entry.def_map.clone())
    }

    /// Shares `def_map`, just built for `crate_` in `db`.
    pub fn insert(&self, db: &RoverDb, crate_: &CrateRef, def_map: &Arc<CrateDefMap>) {
        if !SharedDefMaps::is_shared(crate_) {
            return;
        }
        let Some(files) = def_map
            .file_infos
            .read()
            .keys()
            .map(|&file_id| Some((file_id, db.file_text(file_id)?)))
            .collect()
        else {
            return;
        };
        let cache = MacroExpansionSharedCache::<MacroExpansionError>::get_instance(db);
        let expansions = def_map
            .expansion_name_to_macro_call
            .read()
            .keys()
            .filter_map(|name| {
                let hash = extract_mix_hash_from_expansion_name(name)?;
                let (expansion, stub) = cache.get_expansion_and_stub_if_cached(hash)?;
                Some((hash, expansion, stub))
            })
            .collect();
        let entry = Arc::new(SharedDefMap {
            def_map: def_map.clone(),
            crate_: CrateFingerprint::new(crate_),
            expansion_mode: macro_expansion_manager(db).macro_expansion_mode(db),
            vfs_paths: db.vfs().interned_paths(),
            files,
            expansions,
        });
        let mut entries = self.entries.lock();
        let crate_entries = entries.entry(def_map.crate_).or_default();
        crate_entries.retain(|it| !Arc::ptr_eq(&it.def_map, def_map));
        if crate_entries.len() >= MAX_DEF_MAPS_PER_CRATE {
            crate_entries.remove(0);
        }
        crate_entries.push(entry);
    }

    /// Stops sharing `def_map`, so that databases opening its crate collect the crate again.
    pub fn remove(&self, def_map: &Arc<CrateDefMap>) {
        if let Some(crate_entries) = self.entries.lock().get_mut(&def_map.crate_) {
            crate_entries.retain(|it| !Arc::ptr_eq(&it.def_map, def_map));
        }
    }
}

impl SharedDefMap {
    fn has_same_files(&self, db: &RoverDb) -> bool {
        has_same_file_ids(db, &self.vfs_paths)
            && self.files.iter().all(|(file_id, text)| {
                db.file_text(*file_id)
                    .is_some_and(|it| Arc::ptr_eq(&it, text) || it == *text)
            })
            && !self.def_map.has_any_missed_file_created(db)
    }
}

/// Whether the files of `db` have the ids they had in the database that interned `paths`.
/// File ids are assigned in the order files are discovered, so the ids of files `db` has not
/// discovered yet are assigned by interning them in the same order.
fn has_same_file_ids(db: &RoverDb, paths: &InternedPaths) -> bool {
    let vfs = db.vfs();
    let interned = vfs.interned_paths();
    let common = interned.len().min(paths.len());
    if !interned.has_same_prefix(paths, common) {
        return false;
    }
    paths.iter().skip(common).enumerate().all(|(index, path)| {
        usize::try_from(vfs.intern(path).0).is_ok_and(|id| id == common + index)
    })
}

fn has_same_dependencies(
    def_map: &CrateDefMap,
    all_dependencies_def_maps: &FxHashMap<CrateRef, Arc<CrateDefMap>>,
) -> bool {
    let shared = def_map.all_dependencies_def_maps();
    shared.len() == all_dependencies_def_maps.len()
        && all_dependencies_def_maps
            .iter()
            .all(|(crate_, dependency)| {
                crate_
                    .id()
                    .and_then(|id| shared.get(&id))
                    .is_some_and(|it| Arc::ptr_eq(it, dependency))
            })
}
