//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/DefMapService.kt

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Weak};

use dashmap::DashMap;
use parking_lot::{Mutex, RwLock};
use rover_base::vfs::VfsPath;
use rover_db::RoverDb;
use rover_db::events::{CargoProjectsChanged, FilesChanged, RustPsiChanged};
use rustc_hash::FxHashSet;
use smallvec::SmallVec;

use crate::crate_::{CratePersistentId, CrateRef};
use crate::psi::rs_file::RsFile;
use crate::resolve2::crate_def_map::{CrateDefMap, FileId};

/// Stores a [`CrateDefMap`] and the data needed to determine whether it is up-to-date.
pub struct DefMapHolder {
    pub crate_id: CratePersistentId,

    /// Writes require [`DefMapService::def_maps_build_lock`] or a write transaction. Reads
    /// require only a snapshot (needed for the fast path in
    /// [`DefMapService::get_or_update_if_needed`]).
    def_map: RwLock<Option<Arc<CrateDefMap>>>,

    /// The value of the Rust structure modification tracker at the time when the def map
    /// started to be built. Same access rules as `def_map`.
    def_map_stamp: AtomicI64,

    /// If true then we should rebuild the def map, regardless of `should_recheck` or
    /// `changed_files` values. Any access requires [`DefMapService::def_maps_build_lock`] or a
    /// write transaction.
    should_rebuild: AtomicBool,

    /// If true then we should check every file of the crate for possible modification (using
    /// [`crate::resolve2::FileInfo::modification_stamp`] or `HashCalculator`). Any access
    /// requires [`DefMapService::def_maps_build_lock`] or a write transaction.
    should_recheck: AtomicBool,

    /// Any access requires [`DefMapService::def_maps_build_lock`] or a write transaction.
    pub changed_files: Mutex<FxHashSet<FileId>>,
}

impl DefMapHolder {
    pub fn new(crate_id: CratePersistentId) -> DefMapHolder {
        DefMapHolder {
            crate_id,
            def_map: RwLock::new(None),
            def_map_stamp: AtomicI64::new(-1),
            should_rebuild: AtomicBool::new(true),
            should_recheck: AtomicBool::new(false),
            changed_files: Mutex::new(FxHashSet::default()),
        }
    }

    pub fn def_map(&self) -> Option<Arc<CrateDefMap>> {
        self.def_map.read().clone()
    }

    pub fn has_latest_stamp(&self, db: &RoverDb) -> bool {
        self.def_map_stamp.load(Ordering::Acquire) == structure_modification_count(db)
    }

    fn set_latest_stamp(&self, db: &RoverDb) {
        self.def_map_stamp
            .store(structure_modification_count(db), Ordering::Release);
    }

    pub fn check_has_latest_stamp(&self, db: &RoverDb) {
        todo!()
    }

    pub fn modification_count(&self) -> i64 {
        self.def_map_stamp.load(Ordering::Acquire)
    }

    pub fn should_rebuild(&self) -> bool {
        self.should_rebuild.load(Ordering::Acquire)
    }

    pub fn set_should_rebuild(&self, value: bool) {
        todo!()
    }

    pub fn should_recheck(&self) -> bool {
        self.should_recheck.load(Ordering::Acquire)
    }

    pub fn set_should_recheck(&self, value: bool) {
        todo!()
    }

    pub fn add_changed_file(&self, file: &RsFile) {
        todo!()
    }

    pub fn set_def_map(&self, db: &RoverDb, def_map: Option<Arc<CrateDefMap>>) {
        todo!()
    }

    pub fn update_should_rebuild(&self, db: &RoverDb, crate_: &CrateRef) -> bool {
        todo!()
    }
}

impl fmt::Display for DefMapHolder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.def_map() {
            Some(def_map) => write!(
                f,
                "DefMapHolder({def_map}, stamp={})",
                self.modification_count()
            ),
            None => write!(f, "DefMapHolder(null, stamp={})", self.modification_count()),
        }
    }
}

impl fmt::Debug for DefMapHolder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

fn structure_modification_count(db: &RoverDb) -> i64 {
    db.revisions().rust_structure_tracker().get() as i64
}

pub struct DefMapService {
    /// Concurrent because `DefMapsBuilder` uses multiple threads.
    def_maps: DashMap<CratePersistentId, Arc<DefMapHolder>>,
    pub def_maps_build_lock: Mutex<()>,

    file_id_to_crate_id: DashMap<FileId, SmallVec<[CratePersistentId; 2]>>,

    /// Merged map of [`CrateDefMap::missed_files`] for all crates.
    missed_files: DashMap<VfsPath, CratePersistentId>,

    /// Used as an optimization in [`DefMapService::remove_stale_def_maps`].
    last_checked_top_sorted_crates: Mutex<Option<Weak<[CrateRef]>>>,

    /// The last value of the Rust structure modification tracker when *all* def maps have been
    /// updated.
    all_def_maps_updated_stamp: AtomicI64,
}

impl DefMapService {
    pub fn new() -> DefMapService {
        DefMapService {
            def_maps: DashMap::default(),
            def_maps_build_lock: Mutex::new(()),
            file_id_to_crate_id: DashMap::default(),
            missed_files: DashMap::default(),
            last_checked_top_sorted_crates: Mutex::new(None),
            all_def_maps_updated_stamp: AtomicI64::new(-1),
        }
    }

    /// Possible modifications:
    /// - After IDE restart: full recheck (for each crate compare [`CrateMetaData`] and the
    ///   modification stamp of each file).
    /// - File changed: calculate the hash and compare with the hash stored in
    ///   [`CrateDefMap::file_infos`].
    /// - File added: check whether `missed_files` contains the file path.
    /// - File deleted: check whether `file_id_to_crate_id` contains the file.
    /// - Crate workspace changed: full recheck.
    ///
    /// [`CrateMetaData`]: crate::resolve2::CrateMetaData
    fn setup_listeners(self: &Arc<Self>, db: &RoverDb) {
        todo!()
    }

    pub fn get_def_map_holder(&self, crate_: CratePersistentId) -> Arc<DefMapHolder> {
        self.def_maps
            .entry(crate_)
            .or_insert_with(|| Arc::new(DefMapHolder::new(crate_)))
            .clone()
    }

    pub fn has_def_map_for(&self, crate_: CratePersistentId) -> bool {
        self.def_maps.contains_key(&crate_)
    }

    pub fn set_def_map(
        &self,
        db: &RoverDb,
        crate_: CratePersistentId,
        def_map: Option<Arc<CrateDefMap>>,
    ) {
        todo!()
    }

    fn update_files_maps(&self, crate_: CratePersistentId, def_map: Option<&CrateDefMap>) {
        todo!()
    }

    fn on_file_added(&self, path: &VfsPath) {
        todo!()
    }

    fn on_file_removed(&self, file_id: FileId) {
        todo!()
    }

    pub fn on_file_changed(&self, file: &RsFile) {
        todo!()
    }

    /// Note: we can't use the crate of `file`, because it can trigger resolve.
    pub fn find_crates(&self, file: &RsFile) -> Vec<CratePersistentId> {
        todo!()
    }

    pub fn schedule_rebuild_all_def_maps(&self) {
        todo!()
    }

    pub fn schedule_rebuild_def_map(&self, crate_id: CratePersistentId) {
        self.get_def_map_holder(crate_id).set_should_rebuild(true);
    }

    fn schedule_recheck_all_def_maps(&self) {
        todo!()
    }

    /// Removes def maps of crates not in the crate graph.
    pub fn remove_stale_def_maps(&self, all_crates: &Arc<[CrateRef]>) {
        todo!()
    }

    pub fn set_all_def_maps_up_to_date(&self, db: &RoverDb) {
        self.all_def_maps_updated_stamp
            .store(structure_modification_count(db), Ordering::Release);
    }

    pub fn are_all_def_maps_up_to_date(&self, db: &RoverDb) -> bool {
        self.all_def_maps_updated_stamp.load(Ordering::Acquire) == structure_modification_count(db)
    }

    /// Handles file addition, deletion and renaming (`DefMapPsiTreeChangeListener`).
    fn handle_files_changed(&self, db: &RoverDb, event: &FilesChanged) {
        todo!()
    }

    fn handle_rust_psi_changed(&self, db: &RoverDb, event: &RustPsiChanged) {
        todo!()
    }

    fn handle_cargo_projects_changed(&self, event: &CargoProjectsChanged) {
        todo!()
    }

    /// Ids of crates without a Cargo target (doctest and detached crates), allocated downwards
    /// from `u32::MAX` so they never clash with Cargo-based crate ids.
    pub fn get_next_non_cargo_crate_id() -> CratePersistentId {
        static NEXT_NON_CARGO_CRATE_ID: AtomicU32 = AtomicU32::new(u32::MAX);
        CratePersistentId(NEXT_NON_CARGO_CRATE_ID.fetch_sub(1, Ordering::Relaxed) - 1)
    }
}

impl Default for DefMapService {
    fn default() -> DefMapService {
        DefMapService::new()
    }
}

pub trait DefMapServiceExt {
    fn def_map_service(&self) -> Arc<DefMapService>;
}

impl DefMapServiceExt for RoverDb {
    fn def_map_service(&self) -> Arc<DefMapService> {
        self.service_or_register(|| {
            let service = Arc::new(DefMapService::new());
            service.setup_listeners(self);
            service
        })
    }
}
