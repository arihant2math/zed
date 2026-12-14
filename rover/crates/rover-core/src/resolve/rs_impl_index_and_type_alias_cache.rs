//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/RsImplIndexAndTypeAliasCache.kt

use std::hash::Hash;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use dashmap::DashMap;
use dashmap::mapref::entry::Entry;
use parking_lot::Mutex;
use rover_base::ids::FileId;
use rover_cargo::project::workspace::PackageOrigin;
use rover_db::events::{RustPsiChanged, RustStructureChanged};
use rover_db::relocate::TreeRelocation;
use rover_db::{RoverDb, drop_in_background};
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::psi::ext::RsImplItemExt;
use crate::resolve::indexes::RsAliasIndex;
use crate::resolve::rs_cached_impl_item::RsCachedImplItem;
use crate::resolve2::crate_impls::ImplsDefMap;
use crate::types::ty_fingerprint::TyFingerprint;

type SharedMap<K, T> = Arc<DashMap<K, T, FxBuildHasher>>;

type FingerprintMap<T> = SharedMap<TyFingerprint, T>;

type Impls = Arc<[Arc<RsCachedImplItem>]>;

/// Impls by the timestamp of the [`CrateDefMap`](crate::resolve2::CrateDefMap) they are
/// looked up in and the fingerprint of their self types.
type DefMapImplsMap = SharedMap<(i64, TyFingerprint), CheckedImpls>;

/// Impls by the timestamps of the [`CrateDefMap`](crate::resolve2::CrateDefMap)s they are
/// looked up in and the fingerprint of their self types.
type DefMapsImplsMap = SharedMap<(Arc<[i64]>, TyFingerprint), CheckedImpls>;

/// The most workspace files whose nodes moved, and the most moves, since the impls of
/// workspace crates were last dropped that the cached impls are checked against. Beyond them
/// the impls are dropped, so that impls nobody looks up any more don't keep old versions of
/// edited files alive for long.
const MAX_MOVED_FILES: usize = 16;
const MAX_MOVES: u64 = 256;

/// Cached impls and the generation of node moves (see
/// [`RsImplIndexAndTypeAliasCache::moves_generation`]) they are known to refer to no moved
/// nodes at.
#[derive(Debug, Clone)]
struct CheckedImpls {
    impls: Impls,
    generation: u64,
}

/// The workspace files whose nodes moved since the impls of workspace crates were last
/// dropped. Impls that refer to no node of these files and of their macro expansions stay
/// valid; the others are computed again when they are looked up.
#[derive(Debug, Default)]
struct NodeMoves {
    /// The generation of the last move of the nodes of every file.
    files: FxHashMap<FileId, u64>,
    /// The generation the impls of workspace crates were last dropped at.
    dropped_at: u64,
}

/// Project-wide caches of the impls recorded in
/// [`CrateDefMap`](crate::resolve2::CrateDefMap)s and of
/// [`RsAliasIndex`](crate::resolve::indexes::RsAliasIndex) lookups. The caches are dropped on
/// every Rust structure change. The impls of the def maps of dependencies are kept when only
/// workspace files change: they never refer to nodes of the workspace. The impls refer to
/// nodes, so those that refer to nodes of a file whose nodes moved are computed again, see
/// [`NodeMoves`].
#[derive(Debug, Default)]
pub struct RsImplIndexAndTypeAliasCache {
    /// The impls recorded in a single def map.
    def_map_impls_cache: ImplsCaches,
    /// The impls visible from the crate of a def map: those of the def map itself and of the
    /// def maps of its dependencies.
    crate_impls_cache: ImplsCaches,
    /// The impls of runs of consecutive def maps of the dependencies of a crate that are not
    /// workspace crates, by the timestamps of the def maps. Crates with the same dependencies
    /// share them, like the doctests of a crate, each of which has a def map of its own, and
    /// changes of workspace files leave them valid.
    library_runs_impls_cache: Mutex<Option<DefMapsImplsMap>>,
    type_alias_shallow_index_cache: Mutex<Option<FingerprintMap<Arc<[SmolStr]>>>>,
    type_alias_transitive_index_cache: Mutex<Option<FingerprintMap<Arc<[SmolStr]>>>>,
    node_moves: Mutex<NodeMoves>,
    /// Bumped by every change that moves nodes of a workspace file, read on every lookup.
    moves_generation: AtomicU64,
}

impl RsImplIndexAndTypeAliasCache {
    /// Creates the cache and subscribes it to Rust structure and PSI changes of `db`.
    pub fn new(db: &RoverDb) -> Arc<RsImplIndexAndTypeAliasCache> {
        let cache = Arc::new(RsImplIndexAndTypeAliasCache::default());
        db.events().subscribe::<RustStructureChanged>({
            let cache = Arc::downgrade(&cache);
            move |event| {
                if let Some(cache) = cache.upgrade() {
                    cache.invalidate(event.in_workspace);
                }
            }
        });
        db.events().subscribe::<RustPsiChanged>({
            let cache = Arc::downgrade(&cache);
            move |event| {
                if event.moves_nodes
                    && let Some(cache) = cache.upgrade()
                {
                    cache.nodes_moved(event.file, event.in_workspace);
                }
            }
        });
        cache
    }

    pub fn get_instance(db: &RoverDb) -> Arc<RsImplIndexAndTypeAliasCache> {
        db.service_or_register(|| RsImplIndexAndTypeAliasCache::new(db))
    }

    fn invalidate(&self, in_workspace: bool) {
        self.invalidate_impls(in_workspace);
        drop_in_background((
            self.type_alias_shallow_index_cache.lock().take(),
            self.type_alias_transitive_index_cache.lock().take(),
        ));
    }

    /// Drops the impls of workspace crates, and those of dependencies unless only workspace
    /// files changed.
    fn invalidate_impls(&self, in_workspace: bool) {
        self.def_map_impls_cache.invalidate(in_workspace);
        self.crate_impls_cache.invalidate(in_workspace);
        if !in_workspace {
            drop_in_background(self.library_runs_impls_cache.lock().take());
        }
        let mut moves = self.node_moves.lock();
        moves.files.clear();
        moves.dropped_at = self.moves_generation.load(Ordering::Acquire);
    }

    /// Records that nodes of `file` moved, see [`NodeMoves`]. Impls of dependencies only
    /// refer to nodes of dependencies, so a move in a dependency drops all impls.
    fn nodes_moved(&self, file: FileId, in_workspace: bool) {
        let mut moves = self.node_moves.lock();
        let generation = self.moves_generation.load(Ordering::Acquire);
        if !in_workspace
            || generation - moves.dropped_at >= MAX_MOVES
            || moves.files.len() >= MAX_MOVED_FILES && !moves.files.contains_key(&file)
        {
            drop(moves);
            self.invalidate_impls(in_workspace);
            return;
        }
        moves.files.insert(file, generation + 1);
        self.moves_generation
            .store(generation + 1, Ordering::Release);
    }

    /// Whether `cached` refers to no node of the files whose nodes moved after it was
    /// checked last.
    fn survives_moves(&self, db: &RoverDb, cached: &CheckedImpls) -> bool {
        let moved: Vec<FileId> = self
            .node_moves
            .lock()
            .files
            .iter()
            .filter(|&(_, &generation)| generation > cached.generation)
            .map(|(&file, _)| file)
            .collect();
        moved.into_iter().all(|file| {
            db.rust_syntax(file).is_some_and(|root| {
                let relocation = TreeRelocation::dropping(root);
                cached
                    .impls
                    .iter()
                    .all(|it| it.is_in_dependencies() || it.survives(&relocation))
            })
        })
    }

    /// Looks the impls `key` up in `map`, computing and storing them if they are missing or
    /// refer to moved nodes. Only impls that may include impls of workspace crates
    /// (`in_workspace`) are checked for moved nodes.
    fn get_or_compute_impls<K: Eq + Hash + Clone>(
        &self,
        db: &RoverDb,
        map: &DashMap<K, CheckedImpls, FxBuildHasher>,
        key: &K,
        in_workspace: bool,
        compute: impl FnOnce() -> Impls,
    ) -> Impls {
        let generation = self.moves_generation.load(Ordering::Acquire);
        let cached = map.get(key).map(|it| it.clone());
        if let Some(cached) = cached {
            if cached.generation == generation || !in_workspace {
                return cached.impls;
            }
            if self.survives_moves(db, &cached) {
                map.insert(
                    key.clone(),
                    CheckedImpls {
                        impls: cached.impls.clone(),
                        generation,
                    },
                );
                return cached.impls;
            }
        }
        let impls = compute();
        let checked = CheckedImpls { impls, generation };
        match map.entry(key.clone()) {
            Entry::Occupied(entry) if entry.get().generation == generation => {
                entry.get().impls.clone()
            }
            Entry::Occupied(mut entry) => {
                entry.insert(checked.clone());
                checked.impls
            }
            Entry::Vacant(entry) => entry.insert(checked).impls.clone(),
        }
    }

    fn type_alias_shallow_index_cache(&self) -> FingerprintMap<Arc<[SmolStr]>> {
        get_or_create_map(&self.type_alias_shallow_index_cache)
    }

    fn type_alias_transitive_index_cache(&self) -> FingerprintMap<Arc<[SmolStr]>> {
        get_or_create_map(&self.type_alias_transitive_index_cache)
    }

    /// The impls for types with the fingerprint `tyf` visible from a crate, where `def_maps`
    /// are the def maps of the crate and of its dependencies, the crate's own first, see
    /// [`impls_def_maps`](crate::resolve2::impls_def_maps).
    ///
    /// Note this method may return false positives, see [`TyFingerprint`].
    pub fn find_potential_impls(
        &self,
        db: &RoverDb,
        def_maps: &[ImplsDefMap],
        tyf: &TyFingerprint,
    ) -> Impls {
        let Some((own, dependencies)) = def_maps.split_first() else {
            return Arc::new([]);
        };
        let map = self.crate_impls_cache.map_for(own);
        let key = (own.def_map.timestamp, tyf.clone());
        self.get_or_compute_impls(db, &map, &key, is_workspace(own), || {
            let mut impls = self.find_potential_impls_in_def_map(db, own, tyf).to_vec();
            let workspace = get_or_create_map(&self.def_map_impls_cache.workspace);
            for run in dependencies.chunk_by(|a, b| is_workspace(a) == is_workspace(b)) {
                if is_workspace(&run[0]) {
                    for def_map in run {
                        let found =
                            self.find_potential_impls_in_def_map_of(db, &workspace, def_map, tyf);
                        impls.extend(found.iter().cloned());
                    }
                } else {
                    let found = self.find_potential_impls_in_library_run(db, run, tyf);
                    impls.extend(found.iter().cloned());
                }
            }
            impls.into()
        })
    }

    /// The impls for types with the fingerprint `tyf` in `def_maps`, in this order, where
    /// none of `def_maps` belongs to a workspace crate.
    fn find_potential_impls_in_library_run(
        &self,
        db: &RoverDb,
        def_maps: &[ImplsDefMap],
        tyf: &TyFingerprint,
    ) -> Impls {
        let timestamps: Arc<[i64]> = def_maps.iter().map(|it| it.def_map.timestamp).collect();
        let map = get_or_create_map(&self.library_runs_impls_cache);
        self.get_or_compute_impls(db, &map, &(timestamps, tyf.clone()), false, || {
            let dependencies = get_or_create_map(&self.def_map_impls_cache.dependencies);
            def_maps
                .iter()
                .flat_map(|def_map| {
                    self.find_potential_impls_in_def_map_of(db, &dependencies, def_map, tyf)
                        .to_vec()
                })
                .collect()
        })
    }

    fn find_potential_impls_in_def_map(
        &self,
        db: &RoverDb,
        def_map: &ImplsDefMap,
        tyf: &TyFingerprint,
    ) -> Impls {
        let map = self.def_map_impls_cache.map_for(def_map);
        self.find_potential_impls_in_def_map_of(db, &map, def_map, tyf)
    }

    /// [`RsImplIndexAndTypeAliasCache::find_potential_impls_in_def_map`] with `map`, the part
    /// of the def map impls cache for the origin of `def_map`.
    fn find_potential_impls_in_def_map_of(
        &self,
        db: &RoverDb,
        map: &DefMapImplsMap,
        def_map: &ImplsDefMap,
        tyf: &TyFingerprint,
    ) -> Impls {
        let key = (def_map.def_map.timestamp, tyf.clone());
        self.get_or_compute_impls(db, map, &key, is_workspace(def_map), || {
            def_map
                .find_impls(db, tyf)
                .iter()
                .filter(|it| !it.is_reservation_impl(db))
                .map(|it| RsCachedImplItem::for_impl(db, it))
                .collect()
        })
    }

    fn shallow_find_potential_aliases(&self, db: &RoverDb, tyf: &TyFingerprint) -> Arc<[SmolStr]> {
        get_or_compute(&self.type_alias_shallow_index_cache(), tyf, || {
            RsAliasIndex::find_potential_aliases(db, tyf).into()
        })
    }

    /// The names of all type aliases (transitively) aliasing types with the fingerprint `tyf`.
    pub fn find_potential_aliases(&self, db: &RoverDb, tyf: &TyFingerprint) -> Arc<[SmolStr]> {
        get_or_compute(&self.type_alias_transitive_index_cache(), tyf, || {
            let mut visited = FxHashSet::default();
            visited.insert(tyf.name.clone());
            let mut result = Vec::new();
            let mut queue = self.shallow_find_potential_aliases(db, tyf).to_vec();
            while let Some(alias) = queue.pop() {
                if visited.insert(alias.clone()) {
                    queue.extend(
                        self.shallow_find_potential_aliases(db, &TyFingerprint::new(alias.clone()))
                            .iter()
                            .cloned(),
                    );
                    result.push(alias);
                }
            }
            result.into()
        })
    }
}

/// Impls by def map, split by the origin of the crate of the def map.
#[derive(Debug, Default)]
struct ImplsCaches {
    workspace: Mutex<Option<DefMapImplsMap>>,
    dependencies: Mutex<Option<DefMapImplsMap>>,
}

impl ImplsCaches {
    fn map_for(&self, def_map: &ImplsDefMap) -> DefMapImplsMap {
        if is_workspace(def_map) {
            get_or_create_map(&self.workspace)
        } else {
            get_or_create_map(&self.dependencies)
        }
    }

    fn invalidate(&self, in_workspace: bool) {
        drop_in_background(self.workspace.lock().take());
        if !in_workspace {
            drop_in_background(self.dependencies.lock().take());
        }
    }
}

fn is_workspace(def_map: &ImplsDefMap) -> bool {
    def_map.def_map.meta_data.origin == PackageOrigin::Workspace
}

/// Looks `key` up in `map`, computing and storing the value if it is missing. The computation
/// runs without holding the map's locks, as it may use the cache itself.
fn get_or_compute<K: Eq + Hash + Clone, T: Clone>(
    map: &DashMap<K, T, FxBuildHasher>,
    key: &K,
    compute: impl FnOnce() -> T,
) -> T {
    if let Some(cached) = map.get(key) {
        return cached.clone();
    }
    let value = compute();
    map.entry(key.clone()).or_insert(value).clone()
}

fn get_or_create_map<K: Eq + Hash, T>(cell: &Mutex<Option<SharedMap<K, T>>>) -> SharedMap<K, T> {
    Arc::clone(cell.lock().get_or_insert_with(Default::default))
}
