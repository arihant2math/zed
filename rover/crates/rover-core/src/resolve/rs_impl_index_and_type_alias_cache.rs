//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/RsImplIndexAndTypeAliasCache.kt

use std::sync::Arc;

use dashmap::DashMap;
use parking_lot::Mutex;
use rover_db::RoverDb;
use smol_str::SmolStr;

use crate::resolve::rs_cached_impl_item::RsCachedImplItem;
use crate::types::ty_fingerprint::TyFingerprint;

type FingerprintMap<T> = Arc<DashMap<TyFingerprint, T>>;

/// Project-wide caches of [`RsImplIndex`](crate::resolve::indexes::RsImplIndex) and
/// [`RsAliasIndex`](crate::resolve::indexes::RsAliasIndex) lookups. The caches are dropped on
/// every Rust structure change.
#[derive(Debug, Default)]
pub struct RsImplIndexAndTypeAliasCache {
    impl_index_cache: Mutex<Option<FingerprintMap<Arc<[Arc<RsCachedImplItem>]>>>>,
    type_alias_shallow_index_cache: Mutex<Option<FingerprintMap<Arc<[SmolStr]>>>>,
    type_alias_transitive_index_cache: Mutex<Option<FingerprintMap<Arc<[SmolStr]>>>>,
}

impl RsImplIndexAndTypeAliasCache {
    /// Creates the cache and subscribes it to Rust structure changes of `db`.
    pub fn new(db: &RoverDb) -> Arc<RsImplIndexAndTypeAliasCache> {
        todo!()
    }

    pub fn get_instance(db: &RoverDb) -> Arc<RsImplIndexAndTypeAliasCache> {
        db.service_or_register(|| RsImplIndexAndTypeAliasCache::new(db))
    }

    fn invalidate(&self) {
        todo!()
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
        todo!()
    }

    fn shallow_find_potential_aliases(&self, db: &RoverDb, tyf: &TyFingerprint) -> Arc<[SmolStr]> {
        todo!()
    }

    /// The names of all type aliases (transitively) aliasing types with the fingerprint `tyf`.
    pub fn find_potential_aliases(&self, db: &RoverDb, tyf: &TyFingerprint) -> Arc<[SmolStr]> {
        todo!()
    }
}

fn get_or_create_map<T>(cell: &Mutex<Option<FingerprintMap<T>>>) -> FingerprintMap<T> {
    Arc::clone(cell.lock().get_or_insert_with(Default::default))
}
