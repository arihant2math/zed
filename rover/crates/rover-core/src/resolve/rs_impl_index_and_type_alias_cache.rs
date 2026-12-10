//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/RsImplIndexAndTypeAliasCache.kt

use std::sync::Arc;

use dashmap::DashMap;
use parking_lot::Mutex;
use rover_db::RoverDb;
use rover_db::events::{RustPsiChanged, RustStructureChanged};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::resolve::indexes::{RsAliasIndex, RsImplIndex};
use crate::resolve::rs_cached_impl_item::RsCachedImplItem;
use crate::types::ty_fingerprint::TyFingerprint;

type FingerprintMap<T> = Arc<DashMap<TyFingerprint, T>>;

/// Project-wide caches of [`RsImplIndex`](crate::resolve::indexes::RsImplIndex) and
/// [`RsAliasIndex`](crate::resolve::indexes::RsAliasIndex) lookups. The caches are dropped on
/// every Rust structure change, and the impls, which refer to nodes, whenever nodes move.
#[derive(Debug, Default)]
pub struct RsImplIndexAndTypeAliasCache {
    impl_index_cache: Mutex<Option<FingerprintMap<Arc<[Arc<RsCachedImplItem>]>>>>,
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
                    *cache.impl_index_cache.lock() = None;
                }
            }
        });
        cache
    }

    pub fn get_instance(db: &RoverDb) -> Arc<RsImplIndexAndTypeAliasCache> {
        db.service_or_register(|| RsImplIndexAndTypeAliasCache::new(db))
    }

    fn invalidate(&self) {
        *self.impl_index_cache.lock() = None;
        *self.type_alias_shallow_index_cache.lock() = None;
        *self.type_alias_transitive_index_cache.lock() = None;
    }

    fn impl_index_cache(&self) -> FingerprintMap<Arc<[Arc<RsCachedImplItem>]>> {
        get_or_create_map(&self.impl_index_cache)
    }

    fn type_alias_shallow_index_cache(&self) -> FingerprintMap<Arc<[SmolStr]>> {
        get_or_create_map(&self.type_alias_shallow_index_cache)
    }

    fn type_alias_transitive_index_cache(&self) -> FingerprintMap<Arc<[SmolStr]>> {
        get_or_create_map(&self.type_alias_transitive_index_cache)
    }

    pub fn find_potential_impls(
        &self,
        db: &RoverDb,
        tyf: &TyFingerprint,
    ) -> Arc<[Arc<RsCachedImplItem>]> {
        get_or_compute(&self.impl_index_cache(), tyf, || {
            RsImplIndex::find_potential_impls(db, tyf)
                .into_iter()
                .filter(|it| it.is_valid)
                .map(|it| RsCachedImplItem::for_impl(db, &it.impl_))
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

/// Looks `tyf` up in `map`, computing and storing the value if it is missing. The computation
/// runs without holding the map's locks, as it may use the cache itself.
fn get_or_compute<T: Clone>(
    map: &DashMap<TyFingerprint, T>,
    tyf: &TyFingerprint,
    compute: impl FnOnce() -> T,
) -> T {
    if let Some(cached) = map.get(tyf) {
        return cached.clone();
    }
    let value = compute();
    map.entry(tyf.clone()).or_insert(value).clone()
}

fn get_or_create_map<T>(cell: &Mutex<Option<FingerprintMap<T>>>) -> FingerprintMap<T> {
    Arc::clone(cell.lock().get_or_insert_with(Default::default))
}
