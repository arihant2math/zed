//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/DefMapService.kt

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Weak};

use dashmap::DashMap;
use parking_lot::{Mutex, RwLock};
use rover_base::vfs::{Vfs, VfsPath};
use rover_db::RoverDb;
use rover_db::events::{CargoProjectsChanged, FilesChanged, RustPsiChanged};
use rustc_hash::FxHashSet;
use smallvec::SmallVec;

use crate::crate_::{CratePersistentId, CrateRef};
use crate::psi::rs_file::RsFile;
use crate::resolve2::crate_def_map::{CrateDefMap, FileId, RESOLVE_LOG};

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
        if let Some(def_map) = self.def_map()
            && !self.has_latest_stamp(db)
        {
            tracing::error!(
                target: RESOLVE_LOG,
                "DefMapHolder must have latest stamp right after DefMap({def_map}) was updated. {} vs {}",
                self.modification_count(),
                structure_modification_count(db)
            );
        }
    }

    pub fn modification_count(&self) -> i64 {
        self.def_map_stamp.load(Ordering::Acquire)
    }

    pub fn should_rebuild(&self) -> bool {
        self.should_rebuild.load(Ordering::Acquire)
    }

    pub fn set_should_rebuild(&self, value: bool) {
        self.should_rebuild.store(value, Ordering::Release);
        if value {
            self.def_map_stamp.fetch_sub(1, Ordering::AcqRel);
            self.should_recheck.store(false, Ordering::Release);
            self.changed_files.lock().clear();
        }
    }

    pub fn should_recheck(&self) -> bool {
        self.should_recheck.load(Ordering::Acquire)
    }

    pub fn set_should_recheck(&self, value: bool) {
        self.should_recheck.store(value, Ordering::Release);
        if value {
            self.def_map_stamp.fetch_sub(1, Ordering::AcqRel);
        }
    }

    pub fn add_changed_file(&self, file: &RsFile) {
        if let Some(file_id) = file.file_id() {
            self.add_changed_file_id(file_id);
        }
    }

    fn add_changed_file_id(&self, file_id: FileId) {
        self.changed_files.lock().insert(file_id);
        self.def_map_stamp.fetch_sub(1, Ordering::AcqRel);
    }

    pub fn set_def_map(&self, db: &RoverDb, def_map: Option<Arc<CrateDefMap>>) {
        *self.def_map.write() = def_map;
        self.set_should_rebuild(false);
        self.set_latest_stamp(db);
    }

    pub fn update_should_rebuild(&self, db: &RoverDb, crate_: &CrateRef) -> bool {
        let should_rebuild = self.get_should_rebuild(db, crate_);
        if should_rebuild {
            self.set_should_rebuild(true);
        } else {
            self.set_latest_stamp(db);
        }
        should_rebuild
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

    /// Merged map of [`CrateDefMap::tracked_files`] for all crates.
    tracked_files: DashMap<VfsPath, SmallVec<[CratePersistentId; 2]>>,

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
            tracked_files: DashMap::default(),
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
    /// - External file changed: check whether `tracked_files` contains the file or one of its
    ///   directories; the Rust structure is considered changed since macro expansions do.
    /// - Crate workspace changed: full recheck.
    ///
    /// [`CrateMetaData`]: crate::resolve2::CrateMetaData
    ///
    /// Listeners have no access to the database, so they work with file ids and the VFS only.
    /// Changes of Rust files are always handled here, even with the new macro expansion engine,
    /// where they are handled by the macro expansion manager too; handling a change twice is
    /// harmless.
    fn setup_listeners(self: &Arc<Self>, db: &RoverDb) {
        let events = db.events();
        let vfs = db.vfs().clone();
        let weak_db = db.try_service::<Weak<RoverDb>>();
        events.subscribe::<FilesChanged>({
            let service = self.clone();
            move |event| {
                if service.handle_files_changed(&vfs, event)
                    && let Some(db) = weak_db.as_ref().and_then(|it| it.upgrade())
                {
                    db.revisions().rust_structure_tracker().increment();
                }
            }
        });
        events.subscribe::<RustPsiChanged>({
            let service = self.clone();
            move |event| service.handle_rust_psi_changed(event)
        });
        events.subscribe::<CargoProjectsChanged>({
            let service = self.clone();
            move |event| service.handle_cargo_projects_changed(event)
        });
    }

    pub fn get_def_map_holder(&self, crate_: CratePersistentId) -> Arc<DefMapHolder> {
        self.def_maps
            .entry(crate_)
            .or_insert_with(|| Arc::new(DefMapHolder::new(crate_)))
            .clone()
    }

    /// Whether the `DefMap` of any crate was built.
    pub fn has_built_def_maps(&self) -> bool {
        self.def_maps
            .iter()
            .any(|holder| holder.value().def_map().is_some())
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
        self.update_files_maps(crate_, def_map.as_deref());
        self.get_def_map_holder(crate_).set_def_map(db, def_map);
    }

    fn update_files_maps(&self, crate_: CratePersistentId, def_map: Option<&CrateDefMap>) {
        self.file_id_to_crate_id.retain(|_, crates| {
            crates.retain(|it| *it != crate_);
            !crates.is_empty()
        });
        self.missed_files.retain(|_, it| *it != crate_);
        self.tracked_files.retain(|_, crates| {
            crates.retain(|it| *it != crate_);
            !crates.is_empty()
        });
        if let Some(def_map) = def_map {
            for tracked_file in def_map.tracked_files.read().iter() {
                let mut crates = self.tracked_files.entry(tracked_file.clone()).or_default();
                if !crates.contains(&crate_) {
                    crates.push(crate_);
                }
            }
            for &file_id in def_map.file_infos.read().keys() {
                let mut crates = self.file_id_to_crate_id.entry(file_id).or_default();
                if !crates.contains(&crate_) {
                    crates.push(crate_);
                }
            }
            for missed_file in def_map.missed_files.read().iter() {
                self.missed_files.insert(missed_file.clone(), crate_);
            }
        }
    }

    fn on_file_added(&self, path: &VfsPath) {
        let Some(crate_) = self.missed_files.get(path).map(|it| *it) else {
            return;
        };
        self.get_def_map_holder(crate_).set_should_rebuild(true);
    }

    fn on_file_removed(&self, file_id: FileId) {
        for crate_ in self.find_crates_by_file_id(file_id) {
            self.get_def_map_holder(crate_).set_should_rebuild(true);
        }
    }

    pub fn on_file_changed(&self, file: &RsFile) {
        if let Some(file_id) = file.file_id() {
            self.on_file_id_changed(file_id);
        }
    }

    fn on_file_id_changed(&self, file_id: FileId) {
        for crate_ in self.find_crates_by_file_id(file_id) {
            self.get_def_map_holder(crate_).add_changed_file_id(file_id);
        }
    }

    /// Note: we can't use the crate of `file`, because it can trigger resolve.
    pub fn find_crates(&self, file: &RsFile) -> Vec<CratePersistentId> {
        file.file_id()
            .map(|file_id| self.find_crates_by_file_id(file_id))
            .unwrap_or_default()
    }

    fn find_crates_by_file_id(&self, file_id: FileId) -> Vec<CratePersistentId> {
        self.file_id_to_crate_id
            .get(&file_id)
            .map(|crates| crates.to_vec())
            .unwrap_or_default()
    }

    fn holders(&self) -> Vec<Arc<DefMapHolder>> {
        self.def_maps.iter().map(|it| it.value().clone()).collect()
    }

    pub fn schedule_rebuild_all_def_maps(&self) {
        for holder in self.holders() {
            holder.set_should_rebuild(true);
        }
    }

    fn schedule_recheck_all_def_maps(&self) {
        for holder in self.holders() {
            holder.set_should_recheck(true);
        }
    }

    /// Removes def maps of crates not in the crate graph.
    pub fn remove_stale_def_maps(&self, all_crates: &Arc<[CrateRef]>) {
        // Optimization: proceed only if the list of crates has been changed since a previous
        // check. The lists are compared by reference because they are immutable.
        let previous = self
            .last_checked_top_sorted_crates
            .lock()
            .replace(Arc::downgrade(all_crates));
        if previous
            .and_then(|it| it.upgrade())
            .is_some_and(|it| Arc::ptr_eq(&it, all_crates))
        {
            return;
        }

        let all_crate_ids: FxHashSet<CratePersistentId> =
            all_crates.iter().filter_map(|it| it.id()).collect();
        let mut stale_crates = FxHashSet::default();
        self.def_maps.retain(|crate_, _| {
            let is_stale = !all_crate_ids.contains(crate_);
            if is_stale {
                stale_crates.insert(*crate_);
            }
            !is_stale
        });
        self.file_id_to_crate_id.retain(|_, crates| {
            crates.retain(|it| !stale_crates.contains(it));
            !crates.is_empty()
        });
        self.missed_files.retain(|_, it| !stale_crates.contains(it));
        self.tracked_files.retain(|_, crates| {
            crates.retain(|it| !stale_crates.contains(it));
            !crates.is_empty()
        });
    }

    pub fn set_all_def_maps_up_to_date(&self, db: &RoverDb) {
        self.all_def_maps_updated_stamp
            .store(structure_modification_count(db), Ordering::Release);
    }

    pub fn are_all_def_maps_up_to_date(&self, db: &RoverDb) -> bool {
        self.all_def_maps_updated_stamp.load(Ordering::Acquire) == structure_modification_count(db)
    }

    /// Handles file addition, deletion and renaming (`DefMapPsiTreeChangeListener`), and
    /// changes of external files macro expansions depend on. Returns `true` if a tracked
    /// external file changed.
    fn handle_files_changed(&self, vfs: &Vfs, event: &FilesChanged) -> bool {
        // `DashMap::is_empty` visits every shard, so it is checked once per event.
        let has_tracked_files = !self.tracked_files.is_empty();
        let mut tracked_file_changed = false;
        for &file_id in &event.deleted {
            if has_tracked_files && let Some(path) = vfs.path(file_id) {
                tracked_file_changed |= self.on_tracked_file_changed(&path);
            }
            self.on_file_removed(file_id);
        }
        for &file_id in &event.changed {
            if let Some(path) = vfs.path(file_id) {
                self.on_file_added(&path);
                if has_tracked_files {
                    tracked_file_changed |= self.on_tracked_file_changed(&path);
                }
            }
        }
        tracked_file_changed
    }

    /// Schedules the rebuild of the def maps whose macro expansions depend on `path` (or on a
    /// directory containing it).
    fn on_tracked_file_changed(&self, path: &VfsPath) -> bool {
        let mut crates: SmallVec<[CratePersistentId; 2]> = SmallVec::new();
        let mut current = Some(path.clone());
        while let Some(path) = current {
            if let Some(tracking) = self.tracked_files.get(&path) {
                crates.extend(tracking.iter().copied());
            }
            current = path.parent();
        }
        for &crate_ in &crates {
            self.get_def_map_holder(crate_).set_should_rebuild(true);
        }
        !crates.is_empty()
    }

    fn handle_rust_psi_changed(&self, event: &RustPsiChanged) {
        self.on_file_id_changed(event.file);
    }

    fn handle_cargo_projects_changed(&self, _event: &CargoProjectsChanged) {
        self.schedule_recheck_all_def_maps();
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
