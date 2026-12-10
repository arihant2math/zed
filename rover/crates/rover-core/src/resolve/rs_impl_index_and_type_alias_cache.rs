//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/RsImplIndexAndTypeAliasCache.kt

use std::hash::Hash;
use std::sync::Arc;

use dashmap::DashMap;
use parking_lot::Mutex;
use rover_db::RoverDb;
use rover_db::events::{RustPsiChanged, RustStructureChanged};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::psi::ext::RsImplItemExt;
use crate::resolve::indexes::RsAliasIndex;
use crate::resolve::rs_cached_impl_item::RsCachedImplItem;
use crate::resolve2::crate_impls::ImplsDefMap;
use crate::types::ty_fingerprint::TyFingerprint;

type FingerprintMap<T> = Arc<DashMap<TyFingerprint, T>>;

/// Impls by the timestamp of the [`CrateDefMap`](crate::resolve2::CrateDefMap) they are
/// looked up in and the fingerprint of their self types.
type DefMapImplsMap = Arc<DashMap<(i64, TyFingerprint), Arc<[Arc<RsCachedImplItem>]>>>;

/// Project-wide caches of the impls recorded in
/// [`CrateDefMap`](crate::resolve2::CrateDefMap)s and of
/// [`RsAliasIndex`](crate::resolve::indexes::RsAliasIndex) lookups. The caches are dropped on
/// every Rust structure change, and the impls, which refer to nodes, whenever nodes move.
#[derive(Debug, Default)]
pub struct RsImplIndexAndTypeAliasCache {
    /// The impls recorded in a single def map.
    def_map_impls_cache: Mutex<Option<DefMapImplsMap>>,
    /// The impls visible from the crate of a def map: those of the def map itself and of the
    /// def maps of its dependencies.
    crate_impls_cache: Mutex<Option<DefMapImplsMap>>,
    type_alias_shallow_index_cache: Mutex<Option<FingerprintMap<Arc<[SmolStr]>>>>,
    type_alias_transitive_index_cache: Mutex<Option<FingerprintMap<Arc<[SmolStr]>>>>,
}

impl RsImplIndexAndTypeAliasCache {
    /// Creates the cache and subscribes it to Rust structure and PSI changes of `db`.
    pub fn new(db: &RoverDb) -> Arc<RsImplIndexAndTypeAliasCache> {
        let cache = Arc::new(RsImplIndexAndTypeAliasCache::default());
        db.events().subscribe::<RustStructureChanged>({
            let cache = Arc::downgrade(&cache);
            move |_| {
                if let Some(cache) = cache.upgrade() {
                    cache.invalidate();
                }
            }
        });
        db.events().subscribe::<RustPsiChanged>({
            let cache = Arc::downgrade(&cache);
            move |event| {
                if event.moves_nodes
                    && let Some(cache) = cache.upgrade()
                {
                    cache.invalidate_impls();
                }
            }
        });
        cache
    }

    pub fn get_instance(db: &RoverDb) -> Arc<RsImplIndexAndTypeAliasCache> {
        db.service_or_register(|| RsImplIndexAndTypeAliasCache::new(db))
    }

    fn invalidate(&self) {
        self.invalidate_impls();
        *self.type_alias_shallow_index_cache.lock() = None;
        *self.type_alias_transitive_index_cache.lock() = None;
    }

    fn invalidate_impls(&self) {
        *self.def_map_impls_cache.lock() = None;
        *self.crate_impls_cache.lock() = None;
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
        let compute = || {
            def_maps
                .iter()
                .flat_map(|def_map| {
                    self.find_potential_impls_in_def_map(db, def_map, tyf)
                        .to_vec()
                })
                .collect()
        };
        match def_maps.first() {
            Some(own) => {
                let map = get_or_create_map(&self.crate_impls_cache);
                get_or_compute(&map, &(own.def_map.timestamp, tyf.clone()), compute)
            }
            None => compute(),
        }
    }

    fn find_potential_impls_in_def_map(
        &self,
        db: &RoverDb,
        def_map: &ImplsDefMap,
        tyf: &TyFingerprint,
    ) -> Arc<[Arc<RsCachedImplItem>]> {
        let map = get_or_create_map(&self.def_map_impls_cache);
        get_or_compute(&map, &(def_map.def_map.timestamp, tyf.clone()), || {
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

/// Looks `key` up in `map`, computing and storing the value if it is missing. The computation
/// runs without holding the map's locks, as it may use the cache itself.
fn get_or_compute<K: Eq + Hash + Clone, T: Clone>(
    map: &DashMap<K, T>,
    key: &K,
    compute: impl FnOnce() -> T,
) -> T {
    if let Some(cached) = map.get(key) {
        return cached.clone();
    }
    let value = compute();
    map.entry(key.clone()).or_insert(value).clone()
}

fn get_or_create_map<K: Eq + Hash, T>(
    cell: &Mutex<Option<Arc<DashMap<K, T>>>>,
) -> Arc<DashMap<K, T>> {
    Arc::clone(cell.lock().get_or_insert_with(Default::default))
}
