//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/RsImplIndexAndTypeAliasCache.kt

use std::hash::Hash;
use std::sync::Arc;

use dashmap::DashMap;
use parking_lot::Mutex;
use rover_cargo::project::workspace::PackageOrigin;
use rover_db::events::{RustPsiChanged, RustStructureChanged};
use rover_db::{RoverDb, drop_in_background};
use rustc_hash::{FxBuildHasher, FxHashSet};
use smol_str::SmolStr;

use crate::psi::ext::RsImplItemExt;
use crate::resolve::indexes::RsAliasIndex;
use crate::resolve::rs_cached_impl_item::RsCachedImplItem;
use crate::resolve2::crate_impls::ImplsDefMap;
use crate::types::ty_fingerprint::TyFingerprint;

type SharedMap<K, T> = Arc<DashMap<K, T, FxBuildHasher>>;

type FingerprintMap<T> = SharedMap<TyFingerprint, T>;

/// Impls by the timestamp of the [`CrateDefMap`](crate::resolve2::CrateDefMap) they are
/// looked up in and the fingerprint of their self types.
type DefMapImplsMap =
    Arc<DashMap<(i64, TyFingerprint), Arc<[Arc<RsCachedImplItem>]>, FxBuildHasher>>;

/// Impls by the timestamps of the [`CrateDefMap`](crate::resolve2::CrateDefMap)s they are
/// looked up in and the fingerprint of their self types.
type DependenciesImplsMap =
    Arc<DashMap<(Arc<[i64]>, TyFingerprint), Arc<[Arc<RsCachedImplItem>]>, FxBuildHasher>>;

/// Project-wide caches of the impls recorded in
/// [`CrateDefMap`](crate::resolve2::CrateDefMap)s and of
/// [`RsAliasIndex`](crate::resolve::indexes::RsAliasIndex) lookups. The caches are dropped on
/// every Rust structure change, and the impls, which refer to nodes, whenever nodes move.
/// The impls of the def maps of dependencies are kept when only workspace files change:
/// they never refer to nodes of the workspace.
#[derive(Debug, Default)]
pub struct RsImplIndexAndTypeAliasCache {
    /// The impls recorded in a single def map.
    def_map_impls_cache: ImplsCaches,
    /// The impls visible from the crate of a def map: those of the def map itself and of the
    /// def maps of its dependencies.
    crate_impls_cache: ImplsCaches,
    /// The impls of the dependencies of a crate, by the timestamps of their def maps. Crates
    /// with the same dependencies share them, like the doctests of a crate, each of which has
    /// a def map of its own.
    dependencies_impls_cache: Mutex<Option<DependenciesImplsMap>>,
    type_alias_shallow_index_cache: Mutex<Option<FingerprintMap<Arc<[SmolStr]>>>>,
    type_alias_transitive_index_cache: Mutex<Option<FingerprintMap<Arc<[SmolStr]>>>>,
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
                    cache.invalidate_impls(event.in_workspace);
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
        // The dependencies of a crate may include workspace crates
        drop_in_background(self.dependencies_impls_cache.lock().take());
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
    ) -> Arc<[Arc<RsCachedImplItem>]> {
        let Some((own, dependencies)) = def_maps.split_first() else {
            return Arc::new([]);
        };
        let map = self.crate_impls_cache.map_for(own);
        get_or_compute(&map, &(own.def_map.timestamp, tyf.clone()), || {
            let own_impls = self.find_potential_impls_in_def_map(db, own, tyf);
            let dependency_impls = self.find_potential_impls_in_dependencies(db, dependencies, tyf);
            own_impls
                .iter()
                .chain(dependency_impls.iter())
                .cloned()
                .collect()
        })
    }

    /// The impls for types with the fingerprint `tyf` in `def_maps`, in this order.
    fn find_potential_impls_in_dependencies(
        &self,
        db: &RoverDb,
        def_maps: &[ImplsDefMap],
        tyf: &TyFingerprint,
    ) -> Arc<[Arc<RsCachedImplItem>]> {
        let timestamps: Arc<[i64]> = def_maps.iter().map(|it| it.def_map.timestamp).collect();
        let map = get_or_create_map(&self.dependencies_impls_cache);
        get_or_compute(&map, &(timestamps, tyf.clone()), || {
            let workspace = get_or_create_map(&self.def_map_impls_cache.workspace);
            let dependencies = get_or_create_map(&self.def_map_impls_cache.dependencies);
            def_maps
                .iter()
                .flat_map(|def_map| {
                    let map = if is_workspace(def_map) {
                        &workspace
                    } else {
                        &dependencies
                    };
                    self.find_potential_impls_in_def_map_of(db, map, def_map, tyf)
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
    ) -> Arc<[Arc<RsCachedImplItem>]> {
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
    ) -> Arc<[Arc<RsCachedImplItem>]> {
        get_or_compute(map, &(def_map.def_map.timestamp, tyf.clone()), || {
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
