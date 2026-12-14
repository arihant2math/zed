//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/MacroExpansionSharedCache.kt

use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Instant;

use dashmap::DashMap;
use parking_lot::RwLock;
use rover_base::ids::CratePersistentId;
use rover_base::stdext::HashCode;
use rover_base::stdext::io::{IoDataInputExt, IoDataOutputExt};
use rover_db::persistent::{
    ByteReader, ByteWriter, LoadMetrics, LoadMetricsRecorder, PersistentCache,
};
use rover_db::stubs::StubTree;
use rover_db::{AppliedChange, ChangeError, RoverDb};
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};

use crate::macros::expansion_dependencies::{
    ExpansionDependencies, current_call_site, record_dependencies,
};
use crate::macros::macro_expansion_file_system::{
    MacroExpansionFileSystem, MacroExpansionVfsBatch, expansion_name_to_path,
    macro_expansion_content_root,
};
use crate::macros::macro_expansion_task::MacroExpansionTask;
use crate::macros::proc::ProcMacroExpansionError;
use crate::macros::range_map::RangeMap;
use crate::stubs::stub_serialization::{decode_stub_tree, encode_stub_tree};

/// `$crate` in macro expansions is replaced with this identifier.
const MACRO_DOLLAR_CRATE_IDENTIFIER: &str = "IntellijRustDollarCrate";

/// `FileBasedIndexProjectHandler.ourMinFilesToStartDumbMode`: changing fewer files is applied
/// without dumb mode.
const MIN_FILES_TO_START_DUMB_MODE: usize = 20;

/// The stub built for a macro expansion; `None` if the expansion has no stub.
pub type ExpansionStub = Option<Arc<StubTree>>;

/// A successful macro expansion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpansionResultOk {
    pub text: String,
    pub ranges: RangeMap,
    /// Optimization: offsets of `MACRO_DOLLAR_CRATE_IDENTIFIER` occurrences in [`Self::text`].
    pub dollar_crate_occurrences: Vec<u32>,
}

impl ExpansionResultOk {
    pub fn new(text: String, ranges: RangeMap) -> ExpansionResultOk {
        let dollar_crate_occurrences = text
            .match_indices(MACRO_DOLLAR_CRATE_IDENTIFIER)
            .map(|(offset, _)| offset as u32)
            .collect();
        ExpansionResultOk {
            text,
            ranges,
            dollar_crate_occurrences,
        }
    }

    pub fn shift_dst_ranges_right(&self, offset: u32) -> ExpansionResultOk {
        ExpansionResultOk {
            text: self.text.clone(),
            ranges: RangeMap::new(
                self.ranges
                    .ranges()
                    .iter()
                    .map(|it| it.dst_shift_right(offset))
                    .collect(),
            ),
            dollar_crate_occurrences: self
                .dollar_crate_occurrences
                .iter()
                .map(|it| it + offset)
                .collect(),
        }
    }

    pub fn write_to(&self, out: &mut (impl Write + ?Sized)) -> io::Result<()> {
        out.write_all(&(self.text.len() as u32).to_be_bytes())?;
        out.write_all(self.text.as_bytes())?;
        self.ranges.write_to(out)?;
        out.write_var_int(self.dollar_crate_occurrences.len() as i32)?;
        for &offset in &self.dollar_crate_occurrences {
            out.write_var_int(offset as i32)?;
        }
        Ok(())
    }

    pub fn read_from(input: &mut (impl Read + ?Sized)) -> io::Result<ExpansionResultOk> {
        let mut len = [0; 4];
        input.read_exact(&mut len)?;
        let mut text = vec![0; u32::from_be_bytes(len) as usize];
        input.read_exact(&mut text)?;
        let text =
            String::from_utf8(text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let ranges = RangeMap::read_from(input)?;
        let count = read_non_negative(input)?;
        let dollar_crate_occurrences = (0..count)
            .map(|_| read_non_negative(input))
            .collect::<io::Result<Vec<u32>>>()?;
        Ok(ExpansionResultOk {
            text,
            ranges,
            dollar_crate_occurrences,
        })
    }
}

fn read_non_negative(input: &mut (impl Read + ?Sized)) -> io::Result<u32> {
    u32::try_from(input.read_var_int()?)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "negative value"))
}

/// Whether a cached expansion error may be reused instead of expanding the macro again.
pub trait ExpansionErrorCachePolicy {
    fn can_cache_error(&self) -> bool;
}

/// Proc macros are pretty unstable: a subsequent invocation may succeed.
impl ExpansionErrorCachePolicy for ProcMacroExpansionError {
    fn can_cache_error(&self) -> bool {
        false
    }
}

pub type CachedExpansion<E> = Result<Arc<ExpansionResultOk>, E>;

/// The read-phase cache of macro expansions and their stubs, keyed by the mixed hash of the
/// macro definition and the macro call (see `RsMacroDataWithHash::mix_hash`).
///
/// It is filled while `DefMap`s are built under a `DbSnapshot`, possibly from many threads at
/// once, and never touches the VFS or the stub index: expansion files are materialized later,
/// in a write phase, by [`MacroExpansionFlushPlan::flush_to_db`].
///
/// It lives in memory, so expansions of macro calls that changed are dropped by
/// [`Self::collect_garbage`], and is backed by an optional [`PersistentCache`] (see
/// [`Self::attach_persistent`]) holding the successful expansions and their stubs across
/// restarts, like the persistent cache of IntelliJ Rust.
pub struct MacroExpansionSharedCache<E> {
    expansions: DashMap<HashCode, Slot<CachedExpansion<E>>, FxBuildHasher>,
    stubs: DashMap<HashCode, Slot<Option<Arc<StubTree>>>, FxBuildHasher>,
    /// The external inputs of the expansions that have any, see [`ExpansionDependencies`].
    dependencies: DashMap<HashCode, Arc<ExpansionDependencies>, FxBuildHasher>,
    /// Incremented by every garbage collection.
    generation: AtomicU64,
    persistent: RwLock<Option<Arc<PersistentCache>>>,
    metrics: LoadMetricsRecorder,
}

/// Mixed into the hash of an expansion to get the key of its stub in the persistent cache.
static EXPANSION_STUB_KEY: LazyLock<HashCode> =
    LazyLock::new(|| HashCode::compute("macro expansion stub"));

/// A cached value and the last generation it was used in.
struct Slot<T> {
    value: T,
    used_in: AtomicU64,
}

impl<T: Clone> Slot<T> {
    fn new(value: T, generation: u64) -> Slot<T> {
        Slot {
            value,
            used_in: AtomicU64::new(generation),
        }
    }

    fn use_in(&self, generation: u64) -> T {
        self.used_in.store(generation, Ordering::Relaxed);
        self.value.clone()
    }
}

impl<E> Default for MacroExpansionSharedCache<E> {
    fn default() -> MacroExpansionSharedCache<E> {
        MacroExpansionSharedCache {
            expansions: DashMap::default(),
            stubs: DashMap::default(),
            dependencies: DashMap::default(),
            generation: AtomicU64::new(0),
            persistent: RwLock::new(None),
            metrics: LoadMetricsRecorder::default(),
        }
    }
}

impl<E> std::fmt::Debug for MacroExpansionSharedCache<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MacroExpansionSharedCache")
            .field("expansions", &self.expansions.len())
            .field("stubs", &self.stubs.len())
            .finish()
    }
}

impl<E> MacroExpansionSharedCache<E>
where
    E: ExpansionErrorCachePolicy + Clone + Send + Sync + 'static,
{
    pub fn new() -> MacroExpansionSharedCache<E> {
        MacroExpansionSharedCache::default()
    }

    pub fn get_instance(db: &RoverDb) -> Arc<MacroExpansionSharedCache<E>> {
        db.service_or_register(|| Arc::new(MacroExpansionSharedCache::new()))
    }

    /// Makes expansions and stubs missing in memory come from `cache`, and stores the computed
    /// ones there. The keys of the cache are mixed hashes of macro definitions and calls, so
    /// its fingerprint must cover everything else expansions depend on (the toolchain and the
    /// proc macro artifacts). `None` detaches the current cache.
    pub fn attach_persistent(&self, cache: Option<Arc<PersistentCache>>) {
        *self.persistent.write() = cache;
    }

    pub fn persistent(&self) -> Option<Arc<PersistentCache>> {
        self.persistent.read().clone()
    }

    /// The expansions and stubs computed (by expanding macros and parsing expansions) and
    /// loaded from the persistent cache.
    pub fn metrics(&self) -> LoadMetrics {
        self.metrics.get()
    }

    /// The expansion with `hash` from the persistent cache, copied to memory.
    fn load_persistent_expansion(&self, hash: HashCode) -> Option<Arc<ExpansionResultOk>> {
        let persistent = self.persistent.read().clone()?;
        let start = Instant::now();
        let expansion = persistent.get(hash, |mut bytes| {
            let expansion = ExpansionResultOk::read_from(&mut bytes).ok()?;
            bytes.is_empty().then(|| Arc::new(expansion))
        })?;
        self.metrics.loaded(start);
        self.expansions
            .insert(hash, Slot::new(Ok(expansion.clone()), self.generation()));
        Some(expansion)
    }

    fn store_persistent_expansion(&self, hash: HashCode, expansion: &ExpansionResultOk) {
        let Some(persistent) = self.persistent.read().clone() else {
            return;
        };
        if persistent.contains(hash) {
            return;
        }
        let mut bytes = Vec::with_capacity(expansion.text.len() + 16);
        if expansion.write_to(&mut bytes).is_ok() {
            persistent.insert(hash, bytes);
        }
    }

    /// The stub of the expansion with `hash` from the persistent cache.
    fn load_persistent_stub(&self, hash: HashCode) -> Option<ExpansionStub> {
        let persistent = self.persistent.read().clone()?;
        let start = Instant::now();
        let stub = persistent.get(HashCode::mix(hash, *EXPANSION_STUB_KEY), |bytes| {
            let mut input = ByteReader::new(bytes);
            let stub = if input.read_bool()? {
                Some(Arc::new(decode_stub_tree(&mut input)?))
            } else {
                None
            };
            input.is_empty().then_some(stub)
        })?;
        self.metrics.loaded(start);
        Some(stub)
    }

    fn store_persistent_stub(&self, hash: HashCode, stub: Option<&StubTree>) {
        let Some(persistent) = self.persistent.read().clone() else {
            return;
        };
        let mut out = ByteWriter::new();
        out.write_bool(stub.is_some());
        if let Some(stub) = stub
            && encode_stub_tree(stub, &mut out).is_none()
        {
            return;
        }
        persistent.insert(HashCode::mix(hash, *EXPANSION_STUB_KEY), out.finish());
    }

    /// The expansion with `mix_hash`, computing it with `expand` unless it is cached.
    ///
    /// All results are cached (and available via [`Self::get_expansion_if_cached`]), but errors
    /// that can't be cached (see [`ExpansionErrorCachePolicy`]) are recomputed by every call.
    /// `expand` runs without holding any lock, so it may expand other macros recursively.
    pub fn cached_expand(
        &self,
        mix_hash: HashCode,
        expand: impl FnOnce() -> Result<(String, RangeMap), E>,
    ) -> CachedExpansion<E> {
        if let Some(existing) = self.expansions.get(&mix_hash) {
            let reusable = match &existing.value {
                Ok(_) => true,
                Err(error) => error.can_cache_error(),
            };
            if reusable && self.are_dependencies_up_to_date(mix_hash) {
                return existing.use_in(self.generation());
            }
        } else if let Some(expansion) = self.load_persistent_expansion(mix_hash) {
            return Ok(expansion);
        }
        let start = Instant::now();
        let (value, dependencies) = record_dependencies(None, expand);
        let value = value.map(|(text, ranges)| Arc::new(ExpansionResultOk::new(text, ranges)));
        self.metrics.computed(start);
        // The stub of a previous expansion with the same hash may be stale
        self.stubs.remove(&mix_hash);
        if dependencies.is_empty() {
            self.dependencies.remove(&mix_hash);
            if let Ok(expansion) = &value {
                self.store_persistent_expansion(mix_hash, expansion);
            }
        } else {
            self.dependencies.insert(mix_hash, Arc::new(dependencies));
        }
        self.expansions
            .insert(mix_hash, Slot::new(value.clone(), self.generation()));
        value
    }

    /// Whether the external inputs of the cached expansion with `mix_hash` did not change
    /// (see [`ExpansionDependencies::is_up_to_date`]) for the macro call being expanded on this
    /// thread.
    fn are_dependencies_up_to_date(&self, mix_hash: HashCode) -> bool {
        self.dependencies
            .get(&mix_hash)
            .is_none_or(|dependencies| dependencies.is_up_to_date(current_call_site().as_deref()))
    }

    /// The external inputs of the cached expansion with `hash`, if it has any.
    pub fn dependencies(&self, hash: HashCode) -> Option<Arc<ExpansionDependencies>> {
        self.dependencies.get(&hash).map(|it| it.clone())
    }

    /// Drops the cached expansion with `hash` and its stub, so that the macro is expanded
    /// again. Needed for procedural macros that keep state between invocations.
    pub fn invalidate(&self, hash: HashCode) {
        self.expansions.remove(&hash);
        self.stubs.remove(&hash);
        self.dependencies.remove(&hash);
    }

    pub fn get_expansion_if_cached(&self, hash: HashCode) -> Option<CachedExpansion<E>> {
        if let Some(existing) = self.expansions.get(&hash) {
            return Some(existing.use_in(self.generation()));
        }
        self.load_persistent_expansion(hash).map(Ok)
    }

    /// The successful expansion with `hash` and, if cached, the stub built for it.
    pub fn get_expansion_and_stub_if_cached(
        &self,
        hash: HashCode,
    ) -> Option<(Arc<ExpansionResultOk>, Option<ExpansionStub>)> {
        let expansion = self.get_expansion_if_cached(hash)?.ok()?;
        let stub = self.stubs.get(&hash).map(|it| it.use_in(self.generation()));
        Some((expansion, stub))
    }

    /// Caches an expansion and its stub (if built) computed elsewhere, e.g. by another
    /// database.
    pub fn insert_expansion_and_stub(
        &self,
        hash: HashCode,
        expansion: Arc<ExpansionResultOk>,
        stub: Option<ExpansionStub>,
    ) {
        let generation = self.generation();
        self.expansions
            .insert(hash, Slot::new(Ok(expansion), generation));
        if let Some(stub) = stub {
            self.stubs.insert(hash, Slot::new(stub, generation));
        }
    }

    /// The stub of the expansion with `hash`, built from the expansion text by `build_stub`
    /// unless cached. `None` if the expansion can't have stubs (e.g. it's too large).
    pub fn cached_build_stub(
        &self,
        hash: HashCode,
        build_stub: impl FnOnce() -> Option<Arc<StubTree>>,
    ) -> Option<Arc<StubTree>> {
        if let Some(existing) = self.stubs.get(&hash) {
            return existing.use_in(self.generation());
        }
        // Expansions with external inputs are not persisted, nor are their stubs
        let persist = !self.dependencies.contains_key(&hash);
        let stub = match self.load_persistent_stub(hash).filter(|_| persist) {
            Some(stub) => stub,
            None => {
                let start = Instant::now();
                let stub = build_stub();
                self.metrics.computed(start);
                if persist {
                    self.store_persistent_stub(hash, stub.as_deref());
                }
                stub
            }
        };
        self.stubs
            .insert(hash, Slot::new(stub.clone(), self.generation()));
        stub
    }

    /// Expands the macro (see [`Self::cached_expand`]) and builds the stub of the expansion
    /// text with `build_stub`.
    pub fn create_expansion_stub(
        &self,
        mix_hash: HashCode,
        expand: impl FnOnce() -> Result<(String, RangeMap), E>,
        build_stub: impl FnOnce(&str) -> Option<Arc<StubTree>>,
    ) -> Result<(Option<Arc<StubTree>>, Arc<ExpansionResultOk>), E> {
        let result = self.cached_expand(mix_hash, expand)?;
        let stub = self.cached_build_stub(mix_hash, || build_stub(&result.text));
        Ok((stub, result))
    }

    pub fn len(&self) -> usize {
        self.expansions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.expansions.is_empty()
    }

    /// Drops all cached expansions and stubs, e.g. on "Invalidate Caches".
    pub fn clear(&self) {
        self.expansions.clear();
        self.stubs.clear();
        self.dependencies.clear();
    }

    /// Drops the expansions and stubs that are neither `live` nor used since the previous
    /// collection. Called once the expansion files of the project are up to date: the
    /// expansions of their macro calls are live, while expansions of edited macro calls are
    /// garbage, as well as expansions of macro calls in function bodies that are not used
    /// anymore.
    pub fn collect_garbage(&self, live: impl Fn(HashCode) -> bool) {
        let previous = self.generation.fetch_add(1, Ordering::Relaxed);
        let keep = |hash: &HashCode, used_in: &AtomicU64| {
            used_in.load(Ordering::Relaxed) >= previous || live(*hash)
        };
        self.expansions
            .retain(|hash, slot| keep(hash, &slot.used_in));
        self.stubs.retain(|hash, slot| keep(hash, &slot.used_in));
        self.dependencies
            .retain(|hash, _| self.expansions.contains_key(hash));
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }
}

/// `"<mix_hash>_<order>_<version>.rs"` → `<mix_hash>`
pub fn extract_mix_hash_from_expansion_name(name: &str) -> Option<HashCode> {
    debug_assert!(name.ends_with(".rs") && name.contains('_'), "{name}");
    let index = name.find('_')?;
    HashCode::from_hex_string(&name[..index])
}

/// The expansion files a crate needs, as recorded during its read-phase `DefMap` build
/// (`CrateDefMap::expansion_name_to_macro_call`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateExpansionFiles {
    pub crate_id: CratePersistentId,
    /// `CrateDefMap::expansions_stamp`: the expansion files are only updated when it changes.
    pub timestamp: i64,
    pub expansion_names: FxHashSet<String>,
}

#[derive(Debug, Clone)]
struct FileCreation {
    crate_id: CratePersistentId,
    expansion_name: String,
    expansion: Arc<ExpansionResultOk>,
}

/// The write phase of macro expansion: creates the expansion files required by freshly built
/// `DefMap`s and deletes the stale ones, taking expansion texts from the
/// [`MacroExpansionSharedCache`].
///
/// Built from read-phase results without touching the database, then applied with
/// [`Self::flush_to_db`] outside of any `DbSnapshot`, which writes the files to the
/// [`rover_db::macro_overlay::MacroExpansionOverlay`] and indexes them in a single write
/// transaction.
#[derive(Debug, Clone)]
pub struct MacroExpansionFlushPlan {
    content_root: String,
    live_crates: FxHashSet<CratePersistentId>,
    stale_crate_dirs: Vec<String>,
    creations: Vec<FileCreation>,
    deletions: Vec<String>,
    crate_timestamps: Vec<(CratePersistentId, i64)>,
}

impl MacroExpansionFlushPlan {
    /// Plans the update of the expansion files of the project in `project_directory_name`.
    /// `last_updated_macros_at` holds the `DefMap` timestamps of the last flushed update of
    /// each crate; crates whose timestamp did not change are skipped.
    pub fn new<E>(
        fs: &MacroExpansionFileSystem,
        cache: &MacroExpansionSharedCache<E>,
        project_directory_name: &str,
        all_def_maps: &[CrateExpansionFiles],
        last_updated_macros_at: &FxHashMap<CratePersistentId, i64>,
    ) -> MacroExpansionFlushPlan
    where
        E: ExpansionErrorCachePolicy + Clone + Send + Sync + 'static,
    {
        let content_root = macro_expansion_content_root(project_directory_name);
        let live_crates: FxHashSet<CratePersistentId> =
            all_def_maps.iter().map(|it| it.crate_id).collect();
        let crate_names: FxHashSet<String> =
            live_crates.iter().map(|it| it.0.to_string()).collect();

        let stale_crate_dirs = fs
            .get_directory(&content_root)
            .map(|root| {
                root.children()
                    .filter_map(|it| it.as_dir())
                    .filter(|it| !crate_names.contains(it.name.as_str()))
                    .map(|it| format!("{content_root}/{}", it.name))
                    .collect()
            })
            .unwrap_or_default();

        let def_maps: Vec<&CrateExpansionFiles> = all_def_maps
            .iter()
            .filter(|it| last_updated_macros_at.get(&it.crate_id) != Some(&it.timestamp))
            .collect();

        let mut creations = Vec::new();
        let mut deletions = Vec::new();
        for def_map in &def_maps {
            let existing_files = fs.collect_existing_files(&content_root, def_map.crate_id);
            let mut files_to_create: Vec<&String> = def_map
                .expansion_names
                .iter()
                .filter(|name| !existing_files.contains_key(name.as_str()))
                .collect();
            files_to_create.sort();
            for expansion_name in files_to_create {
                let Some(mix_hash) = extract_mix_hash_from_expansion_name(expansion_name) else {
                    continue;
                };
                let Some(Ok(expansion)) = cache.get_expansion_if_cached(mix_hash) else {
                    continue;
                };
                creations.push(FileCreation {
                    crate_id: def_map.crate_id,
                    expansion_name: expansion_name.clone(),
                    expansion,
                });
            }
            deletions.extend(
                existing_files
                    .iter()
                    .filter(|(name, _)| !def_map.expansion_names.contains(name.as_str()))
                    .map(|(_, path)| path.clone()),
            );
        }

        MacroExpansionFlushPlan {
            content_root,
            live_crates,
            stale_crate_dirs,
            creations,
            deletions,
            crate_timestamps: def_maps
                .iter()
                .map(|it| (it.crate_id, it.timestamp))
                .collect(),
        }
    }

    /// Whether flushing would change no file.
    pub fn is_empty(&self) -> bool {
        self.stale_crate_dirs.is_empty() && self.creations.is_empty() && self.deletions.is_empty()
    }

    pub fn content_root(&self) -> &str {
        &self.content_root
    }

    /// Writes the planned changes to `db` in one write transaction and records the flushed
    /// `DefMap` timestamps in `last_updated_macros_at`. Must not be called while holding a
    /// `DbSnapshot`.
    pub fn flush_to_db(
        self,
        db: &RoverDb,
        last_updated_macros_at: &mut FxHashMap<CratePersistentId, i64>,
    ) -> Result<AppliedChange, ChangeError> {
        if self.is_empty() {
            self.record_flushed(last_updated_macros_at);
            return Ok(AppliedChange {
                revision: db.revisions().global_rev(),
                ..AppliedChange::default()
            });
        }
        let fs = MacroExpansionFileSystem::get_instance(db);
        let mut batch = MacroExpansionVfsBatch::new(&fs, self.content_root.clone());
        for dir in &self.stale_crate_dirs {
            batch.delete_file(dir);
        }
        let try_fast_path = !batch.has_changes()
            && self.creations.len() == self.deletions.len()
            && self.creations.len() < MIN_FILES_TO_START_DUMB_MODE;
        if try_fast_path {
            self.move_deleted_files_to_created(&mut batch);
        } else {
            for creation in &self.creations {
                batch.create_file_for_crate(
                    creation.crate_id,
                    &creation.expansion_name,
                    &creation.expansion.text,
                    Some(creation.expansion.ranges.clone()),
                );
            }
            for path in &self.deletions {
                batch.delete_file(path);
            }
        }
        let applied = batch.apply_to_db(db)?;
        self.record_flushed(last_updated_macros_at);
        Ok(applied)
    }

    fn record_flushed(self, last_updated_macros_at: &mut FxHashMap<CratePersistentId, i64>) {
        last_updated_macros_at.retain(|crate_id, _| self.live_crates.contains(crate_id));
        last_updated_macros_at.extend(self.crate_timestamps);
    }

    /// An optimization for a small number of changed macros (e.g. typing in a macro call):
    /// instead of deleting a stale file and creating a new one, the stale file is moved to the
    /// path of the new one and rewritten.
    fn move_deleted_files_to_created(&self, batch: &mut MacroExpansionVfsBatch<'_>) {
        debug_assert_eq!(self.creations.len(), self.deletions.len());
        for (old_path, creation) in self.deletions.iter().zip(&self.creations) {
            let new_path = format!(
                "{}/{}/{}",
                self.content_root,
                creation.crate_id.0,
                expansion_name_to_path(&creation.expansion_name)
            );
            if parent_path(old_path) == parent_path(&new_path) {
                MacroExpansionTask::MOVE_TO_THE_SAME_DIR.hit();
            }
            batch.move_file(
                old_path,
                &new_path,
                &creation.expansion.text,
                Some(creation.expansion.ranges.clone()),
            );
        }
    }
}

fn parent_path(path: &str) -> &str {
    path.rfind('/').map_or("", |index| &path[..index])
}

/// Synchronously materializes the expansions of `all_def_maps` in tests, where the macro
/// expansion task runs on the calling thread.
pub fn update_in_unit_test_mode<E>(
    db: &RoverDb,
    cache: &MacroExpansionSharedCache<E>,
    project_directory_name: &str,
    all_def_maps: &[CrateExpansionFiles],
    last_updated_macros_at: &mut FxHashMap<CratePersistentId, i64>,
) -> Result<AppliedChange, ChangeError>
where
    E: ExpansionErrorCachePolicy + Clone + Send + Sync + 'static,
{
    let fs = MacroExpansionFileSystem::get_instance(db);
    MacroExpansionFlushPlan::new(
        &fs,
        cache,
        project_directory_name,
        all_def_maps,
        last_updated_macros_at,
    )
    .flush_to_db(db, last_updated_macros_at)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rayon::prelude::*;
    use rover_base::openapiext::TestmarkPred;

    use super::*;
    use crate::macros::expansion_dependencies::{
        ProcMacroCallSite, track_call_site, track_file, with_call_site,
    };
    use crate::macros::macro_expansion_file_system::expansion_name_to_path;
    use crate::macros::range_map::MappedTextRange;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TestError {
        cacheable: bool,
    }

    impl ExpansionErrorCachePolicy for TestError {
        fn can_cache_error(&self) -> bool {
            self.cacheable
        }
    }

    fn ranges(len: usize) -> RangeMap {
        RangeMap::from_range(MappedTextRange::new(0, 0, len as u32))
    }

    fn expansion(text: &str) -> Result<(String, RangeMap), TestError> {
        Ok((text.to_owned(), ranges(text.len())))
    }

    fn name(hash: HashCode, order: u32) -> String {
        format!("{hash}_{order}_1.rs")
    }

    #[test]
    fn expansion_result_ok() {
        let text = "IntellijRustDollarCrate::foo(); IntellijRustDollarCrate::bar()";
        let result = ExpansionResultOk::new(text.to_owned(), ranges(text.len()));
        assert_eq!(result.dollar_crate_occurrences, [0, 32]);
        let shifted = result.shift_dst_ranges_right(10);
        assert_eq!(shifted.dollar_crate_occurrences, [10, 42]);
        assert_eq!(
            shifted.ranges.ranges(),
            [MappedTextRange::new(0, 10, text.len() as u32)]
        );

        let mut bytes = Vec::new();
        result.write_to(&mut bytes).unwrap();
        assert_eq!(
            ExpansionResultOk::read_from(&mut bytes.as_slice()).unwrap(),
            result
        );
    }

    #[test]
    fn mix_hash_of_expansion_name() {
        let hash = HashCode::compute("foo");
        assert_eq!(
            extract_mix_hash_from_expansion_name(&name(hash, 2)),
            Some(hash)
        );
    }

    #[test]
    fn caches_expansions_and_cacheable_errors_only() {
        let cache = MacroExpansionSharedCache::<TestError>::new();
        let calls = AtomicUsize::new(0);
        let expand = |result: Result<(String, RangeMap), TestError>| {
            calls.fetch_add(1, Ordering::Relaxed);
            result
        };

        let ok = HashCode::compute("ok");
        let first = cache
            .cached_expand(ok, || expand(expansion("struct S;")))
            .unwrap();
        let second = cache
            .cached_expand(ok, || expand(expansion("other")))
            .unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(calls.load(Ordering::Relaxed), 1);

        let cacheable = HashCode::compute("cacheable");
        let error = TestError { cacheable: true };
        assert_eq!(
            cache.cached_expand(cacheable, || expand(Err(error.clone()))),
            Err(error.clone())
        );
        assert_eq!(
            cache.cached_expand(cacheable, || expand(expansion("x"))),
            Err(error)
        );
        assert_eq!(calls.load(Ordering::Relaxed), 2);

        // Unstable errors are cached but recomputed on the next expansion
        let unstable = HashCode::compute("unstable");
        let error = TestError { cacheable: false };
        assert_eq!(
            cache.cached_expand(unstable, || expand(Err(error.clone()))),
            Err(error.clone())
        );
        assert_eq!(cache.get_expansion_if_cached(unstable), Some(Err(error)));
        assert_eq!(
            cache
                .cached_expand(unstable, || expand(expansion("y")))
                .unwrap()
                .text,
            "y"
        );
        assert_eq!(calls.load(Ordering::Relaxed), 4);

        assert!(
            cache
                .get_expansion_if_cached(HashCode::compute("missing"))
                .is_none()
        );
        assert!(!ProcMacroExpansionError::Timeout(1).can_cache_error());
    }

    #[test]
    fn expansions_depending_on_changed_external_files_are_recomputed() {
        let dir = tempfile::tempdir().unwrap();
        let proto = camino::Utf8PathBuf::from_path_buf(dir.path().join("api.proto")).unwrap();
        std::fs::write(&proto, "message A {}").unwrap();
        let cache = MacroExpansionSharedCache::<TestError>::new();
        let hash = HashCode::compute("tonic");
        let expand = |text: &str| {
            let text = text.to_owned();
            let proto = proto.clone();
            move || {
                track_file(&proto);
                expansion(&text)
            }
        };

        let first = cache.cached_expand(hash, expand("struct A;")).unwrap();
        let stub = cache.cached_build_stub(hash, || None);
        assert!(stub.is_none());
        assert_eq!(
            cache
                .dependencies(hash)
                .unwrap()
                .files()
                .collect::<Vec<_>>(),
            [proto.as_path()]
        );
        assert_eq!(
            cache.cached_expand(hash, expand("unused")).unwrap().text,
            first.text
        );

        std::fs::write(&proto, "message A { int32 b = 1; }").unwrap();
        let second = cache
            .cached_expand(hash, expand("struct A { b: i32 }"))
            .unwrap();
        assert_eq!(second.text, "struct A { b: i32 }");
        assert_eq!(
            cache.cached_expand(hash, expand("unused")).unwrap().text,
            second.text
        );

        cache.invalidate(hash);
        assert!(cache.get_expansion_if_cached(hash).is_none());
        assert!(cache.dependencies(hash).is_none());
    }

    #[test]
    fn expansions_depending_on_the_call_site_are_recomputed_when_it_moves() {
        let cache = MacroExpansionSharedCache::<TestError>::new();
        let hash = HashCode::compute("location");
        let site = |body_offset| {
            Some(Arc::new(ProcMacroCallSite {
                path: camino::Utf8PathBuf::from("/src/main.rs"),
                text: Arc::from("location!(x); location!(x);"),
                body_offset,
            }))
        };
        let expand = |text: &'static str| {
            move || {
                track_call_site();
                expansion(text)
            }
        };
        let at = |body_offset, text| {
            with_call_site(site(body_offset), || {
                cache.cached_expand(hash, expand(text))
            })
            .unwrap()
            .text
            .clone()
        };
        assert_eq!(at(10, "1:11"), "1:11");
        assert_eq!(at(10, "unused"), "1:11");
        assert_eq!(at(24, "1:25"), "1:25");
    }

    #[test]
    fn caches_stubs() {
        let cache = MacroExpansionSharedCache::<TestError>::new();
        let hash = HashCode::compute("stub");
        let built = AtomicUsize::new(0);
        let build = |text: &str| {
            built.fetch_add(1, Ordering::Relaxed);
            assert_eq!(text, "struct S;");
            None
        };
        let (stub, result) = cache
            .create_expansion_stub(hash, || expansion("struct S;"), build)
            .unwrap();
        assert!(stub.is_none());
        assert_eq!(result.text, "struct S;");
        cache
            .create_expansion_stub(hash, || expansion("x"), build)
            .unwrap();
        assert_eq!(built.load(Ordering::Relaxed), 1);
        cache.clear();
        assert!(cache.is_empty());
    }

    #[test]
    fn persistent_cache_survives_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let fingerprint = HashCode::compute("rustc 1.0");
        let open = || {
            let cache = MacroExpansionSharedCache::<TestError>::new();
            cache.attach_persistent(Some(Arc::new(PersistentCache::open(
                dir.path(),
                "macros",
                fingerprint,
            ))));
            cache
        };
        let [ok, failed] = ["ok", "failed"].map(HashCode::compute);
        let text = "struct S; impl IntellijRustDollarCrate::T for S {}";
        let build_stub = |text: &str| {
            let file = rover_syntax::parser::parse_file_with_origin(
                text,
                rover_syntax::red::TreeOrigin::synthetic(),
            );
            Some(Arc::new(crate::stubs::stub_builder::RsStubBuilder::build(
                &file.syntax_node(),
            )))
        };

        let cold = open();
        let (stub, expansion) = cold
            .create_expansion_stub(ok, || expansion(text), build_stub)
            .unwrap();
        let _ = cold.cached_expand(failed, || Err(TestError { cacheable: true }));
        assert!(cold.persistent().unwrap().save().unwrap());

        let warm = open();
        let (warm_stub, warm_expansion) = warm
            .create_expansion_stub(
                ok,
                || panic!("must be persisted"),
                |_| panic!("must be persisted"),
            )
            .unwrap();
        assert_eq!(*warm_expansion, *expansion);
        assert_eq!(warm_expansion.dollar_crate_occurrences, [15]);
        assert_eq!(warm_stub.unwrap().nodes(), stub.unwrap().nodes());
        // Errors are not persisted
        let calls = AtomicUsize::new(0);
        let _ = warm.cached_expand(failed, || {
            calls.fetch_add(1, Ordering::Relaxed);
            Err(TestError { cacheable: true })
        });
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert_eq!(warm.persistent().unwrap().stats().hits, 2);
        let metrics = warm.metrics();
        assert_eq!((metrics.computed, metrics.loaded), (1, 2));
        assert_eq!(cold.metrics().computed, 3);
    }

    #[test]
    fn expansions_with_external_inputs_are_not_persisted() {
        let dir = tempfile::tempdir().unwrap();
        let proto = camino::Utf8PathBuf::from_path_buf(dir.path().join("api.proto")).unwrap();
        std::fs::write(&proto, "message A {}").unwrap();
        let open = || {
            let cache = MacroExpansionSharedCache::<TestError>::new();
            cache.attach_persistent(Some(Arc::new(PersistentCache::open(
                dir.path(),
                "macros",
                HashCode::compute("rustc 1.0"),
            ))));
            cache
        };
        let hash = HashCode::compute("prost");
        let expand = |text: &'static str| {
            let proto = proto.clone();
            move || {
                track_file(&proto);
                expansion(text)
            }
        };

        let cold = open();
        cold.cached_expand(hash, expand("struct A;")).unwrap();
        cold.cached_build_stub(hash, || None);
        cold.persistent().unwrap().save().unwrap();

        std::fs::write(&proto, "message A { int32 b = 1; }").unwrap();
        let warm = open();
        let built = AtomicUsize::new(0);
        let (_, expansion) = warm
            .create_expansion_stub(hash, expand("struct A { b: i32 }"), |_| {
                built.fetch_add(1, Ordering::Relaxed);
                None
            })
            .unwrap();
        assert_eq!(expansion.text, "struct A { b: i32 }");
        assert_eq!(built.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn garbage_collection_drops_unused_expansions() {
        let cache = MacroExpansionSharedCache::<TestError>::new();
        let [live, used, edited] = ["live", "used", "edited"].map(HashCode::compute);
        for hash in [live, used, edited] {
            cache
                .cached_expand(hash, || expansion("struct S;"))
                .unwrap();
            cache.cached_build_stub(hash, || None);
        }
        // Everything was used since the last collection
        cache.collect_garbage(|hash| hash == live);
        assert_eq!(cache.len(), 3);

        cache.cached_expand(used, || expansion("other")).unwrap();
        cache.collect_garbage(|hash| hash == live);
        assert_eq!(cache.len(), 2);
        assert!(cache.get_expansion_if_cached(edited).is_none());
        assert!(cache.get_expansion_if_cached(used).is_some());

        cache.collect_garbage(|_| false);
        cache.collect_garbage(|_| false);
        assert!(cache.is_empty());
        let rebuilt = AtomicUsize::new(0);
        cache.cached_build_stub(live, || {
            rebuilt.fetch_add(1, Ordering::Relaxed);
            None
        });
        assert_eq!(rebuilt.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn read_phase_is_parallel_and_does_not_touch_the_db() {
        let db = RoverDb::new();
        let revision = db.revisions().global_rev();
        let cache = MacroExpansionSharedCache::<TestError>::get_instance(&db);
        let calls = AtomicUsize::new(0);
        let snapshot = db.snapshot();
        (0..256).into_par_iter().for_each(|i| {
            let hash = HashCode::compute(&(i % 16).to_string());
            let result = cache.cached_expand(hash, || {
                calls.fetch_add(1, Ordering::Relaxed);
                expansion(&format!("struct S{};", i % 16))
            });
            assert_eq!(result.unwrap().text, format!("struct S{};", i % 16));
        });
        drop(snapshot);
        assert_eq!(cache.len(), 16);
        assert!(calls.load(Ordering::Relaxed) >= 16);
        assert!(db.macro_overlay().is_empty());
        assert_eq!(db.revisions().global_rev(), revision);
    }

    #[test]
    fn two_phase_flush() {
        let db = RoverDb::new();
        let cache = MacroExpansionSharedCache::<TestError>::get_instance(&db);
        let fs = MacroExpansionFileSystem::get_instance(&db);
        let mut last_updated = FxHashMap::default();

        // Read phase
        let foo = HashCode::compute("foo");
        let bar = HashCode::compute("bar");
        let failed = HashCode::compute("failed");
        cache
            .cached_expand(foo, || expansion("struct Foo;"))
            .unwrap();
        cache
            .cached_expand(bar, || expansion("struct Bar;"))
            .unwrap();
        let _ = cache.cached_expand(failed, || Err(TestError { cacheable: true }));
        let crate_1 = CrateExpansionFiles {
            crate_id: CratePersistentId(1),
            timestamp: 1,
            expansion_names: [name(foo, 1), name(bar, 1), name(failed, 1)]
                .into_iter()
                .collect(),
        };
        let crate_2 = CrateExpansionFiles {
            crate_id: CratePersistentId(2),
            timestamp: 1,
            expansion_names: [name(foo, 1)].into_iter().collect(),
        };
        assert!(db.macro_overlay().is_empty());

        // Write phase
        let applied = update_in_unit_test_mode(
            &db,
            &cache,
            "proj",
            &[crate_1.clone(), crate_2.clone()],
            &mut last_updated,
        )
        .unwrap();
        assert_eq!(applied.changed_files.len(), 3);
        assert_eq!(db.macro_overlay().len(), 3);
        let foo_path = format!(
            "/rust_expanded_macros/proj/1/{}",
            expansion_name_to_path(&name(foo, 1))
        );
        let foo_file = db.macro_overlay().file_id(db.vfs(), &foo_path).unwrap();
        assert_eq!(&*db.file_text(foo_file).unwrap(), "struct Foo;");
        assert_eq!(fs.range_map(&foo_path).as_deref(), Some(&ranges(11)));
        assert_eq!(
            last_updated,
            FxHashMap::from_iter([(CratePersistentId(1), 1), (CratePersistentId(2), 1)])
        );

        // Unchanged DefMaps: nothing to do
        let plan = MacroExpansionFlushPlan::new(
            &fs,
            &cache,
            "proj",
            &[crate_1.clone(), crate_2.clone()],
            &last_updated,
        );
        assert!(plan.is_empty());

        // `bar` is not needed anymore, crate 2 is gone
        let baz = HashCode::compute("baz");
        cache
            .cached_expand(baz, || expansion("struct Baz;"))
            .unwrap();
        let crate_1 = CrateExpansionFiles {
            crate_id: CratePersistentId(1),
            timestamp: 2,
            expansion_names: [name(foo, 1), name(baz, 1)].into_iter().collect(),
        };
        let plan = MacroExpansionFlushPlan::new(
            &fs,
            &cache,
            "proj",
            std::slice::from_ref(&crate_1),
            &last_updated,
        );
        assert!(!plan.is_empty());
        let applied = plan.flush_to_db(&db, &mut last_updated).unwrap();
        assert_eq!(applied.deleted_files.len(), 2);
        assert_eq!(db.macro_overlay().len(), 2);
        // The unchanged file is kept as is
        assert_eq!(
            db.macro_overlay().file_id(db.vfs(), &foo_path),
            Some(foo_file)
        );
        assert!(fs.exists(&foo_path));
        assert!(!fs.exists("/rust_expanded_macros/proj/2"));
        assert_eq!(
            last_updated,
            FxHashMap::from_iter([(CratePersistentId(1), 2)])
        );
        let mut names: Vec<_> = fs
            .collect_existing_files("/rust_expanded_macros/proj", CratePersistentId(1))
            .into_keys()
            .collect();
        names.sort();
        let mut expected = vec![name(foo, 1), name(baz, 1)];
        expected.sort();
        assert_eq!(names, expected);
    }

    #[test]
    fn fast_path_moves_stale_files() {
        let db = RoverDb::new();
        let cache = MacroExpansionSharedCache::<TestError>::get_instance(&db);
        let fs = MacroExpansionFileSystem::get_instance(&db);
        let mut last_updated = FxHashMap::default();
        let path = |hash: HashCode| {
            format!(
                "/rust_expanded_macros/proj/1/{}",
                expansion_name_to_path(&name(hash, 1))
            )
        };
        let update = |hash: HashCode, timestamp: i64, last_updated: &mut FxHashMap<_, _>| {
            let crate_1 = CrateExpansionFiles {
                crate_id: CratePersistentId(1),
                timestamp,
                expansion_names: [name(hash, 1)].into_iter().collect(),
            };
            update_in_unit_test_mode(&db, &cache, "proj", &[crate_1], last_updated).unwrap();
        };

        let old = HashCode::from_hex_string("ab00000000000000000000000000000000000000").unwrap();
        let same_dir =
            HashCode::from_hex_string("ab11111111111111111111111111111111111111").unwrap();
        let other_dir =
            HashCode::from_hex_string("cd00000000000000000000000000000000000000").unwrap();
        for (hash, text) in [
            (old, "fn a() {}"),
            (same_dir, "fn b() {}"),
            (other_dir, "fn c() {}"),
        ] {
            cache.cached_expand(hash, || expansion(text)).unwrap();
        }
        update(old, 1, &mut last_updated);
        let old_timestamp = fs.timestamp(&path(old)).unwrap();

        MacroExpansionTask::MOVE_TO_THE_SAME_DIR
            .check_hit(|| update(same_dir, 2, &mut last_updated));
        assert!(!fs.exists(&path(old)));
        assert!(fs.timestamp(&path(same_dir)).unwrap() > old_timestamp);
        assert_eq!(fs.range_map(&path(same_dir)).as_deref(), Some(&ranges(9)));
        let file = db
            .macro_overlay()
            .file_id(db.vfs(), &path(same_dir))
            .unwrap();
        assert_eq!(&*db.file_text(file).unwrap(), "fn b() {}");
        assert_eq!(db.macro_overlay().len(), 1);

        MacroExpansionTask::MOVE_TO_THE_SAME_DIR
            .check_not_hit(|| update(other_dir, 3, &mut last_updated));
        assert!(!fs.exists(&path(same_dir)));
        let file = db
            .macro_overlay()
            .file_id(db.vfs(), &path(other_dir))
            .unwrap();
        assert_eq!(&*db.file_text(file).unwrap(), "fn c() {}");
        assert_eq!(db.macro_overlay().len(), 1);
    }
}
