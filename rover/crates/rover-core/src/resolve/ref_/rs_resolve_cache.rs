//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsResolveCache.kt

use std::any::Any;
use std::sync::Arc;

use dashmap::DashMap;
use parking_lot::Mutex;
use rover_base::openapiext::Testmark;
use rover_db::events::RustPsiChanged;
use rover_db::{CacheNs, RoverDb};
use rover_syntax::ptr::NodeKey;
use rustc_hash::FxBuildHasher;

use crate::psi::element::PsiElement;

type CachedValue = Arc<dyn Any + Send + Sync>;

type ResolveMap = DashMap<NodeKey, CachedValue, FxBuildHasher>;

/// Memoized resolve results, inspired by the IntelliJ platform's `ResolveCache`. Unlike the
/// platform cache, which is invalidated on any PSI change, values are invalidated according to
/// their [`ResolveCacheDependency`], see `RsPsiManager::rust_structure_modification_tracker`.
pub struct RsResolveCache {
    /// Cleared on a Rust structure change.
    rust_structure_dependent_cache: Mutex<Option<Arc<ResolveMap>>>,
    /// Cleared on any PSI change.
    any_psi_change_dependent_cache: Mutex<Option<Arc<ResolveMap>>>,
}

impl RsResolveCache {
    /// Creates the cache and subscribes it to the Rust structure and PSI change events of `db`.
    pub fn new(db: &RoverDb) -> Arc<RsResolveCache> {
        todo!()
    }

    pub fn get_instance(db: &RoverDb) -> Arc<RsResolveCache> {
        db.service_or_register(|| RsResolveCache::new(db))
    }

    /// The cached value of `key`, or a new value computed by `resolver` and cached according
    /// to `dep`. The computation is recursion-guarded by `key`: a recursive request of `key`
    /// returns `None`.
    pub fn resolve_with_caching<K, V>(
        &self,
        db: &RoverDb,
        key: &K,
        dep: ResolveCacheDependency,
        resolver: impl FnOnce(&K) -> V,
    ) -> Option<V>
    where
        K: PsiElement,
        V: Clone + Send + Sync + 'static,
    {
        todo!()
    }

    pub fn get_cached<V>(
        &self,
        db: &RoverDb,
        key: &impl PsiElement,
        dep: ResolveCacheDependency,
    ) -> Option<V>
    where
        V: Clone + Send + Sync + 'static,
    {
        todo!()
    }

    /// Elements of trees without change tracking (code fragments, injected code) depend on any
    /// PSI change.
    fn refine_dependency(
        &self,
        db: &RoverDb,
        key: &impl PsiElement,
        dep: ResolveCacheDependency,
    ) -> ResolveCacheDependency {
        todo!()
    }

    fn get_cache_for(
        &self,
        db: &RoverDb,
        element: &impl PsiElement,
        dep: ResolveCacheDependency,
    ) -> Arc<ResolveMap> {
        todo!()
    }

    fn cache(&self, map: &ResolveMap, element: NodeKey, result: CachedValue) {
        todo!()
    }

    fn rust_structure_dependent_cache(&self) -> Arc<ResolveMap> {
        get_or_create_map(&self.rust_structure_dependent_cache)
    }

    fn any_psi_change_dependent_cache(&self) -> Arc<ResolveMap> {
        get_or_create_map(&self.any_psi_change_dependent_cache)
    }

    fn on_rust_structure_changed(&self) {
        todo!()
    }

    fn on_any_psi_changed(&self) {
        todo!()
    }

    /// Drops the values of reference elements of the changed file from the Rust structure
    /// dependent cache: the file may have changed without a Rust structure change, so the
    /// cached values of its references may be stale.
    fn on_rust_psi_changed(&self, event: &RustPsiChanged) {
        todo!()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RsResolveCacheTestmarks;

impl RsResolveCacheTestmarks {
    pub const RUST_STRUCTURE_DEPENDENT_CACHE_CLEARED: Testmark =
        Testmark::new("RustStructureDependentCacheCleared");
    pub const REMOVE_CHANGED_ELEMENT: Testmark = Testmark::new("RemoveChangedElement");
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResolveCacheDependency {
    /// Depends on the nearest `RsModificationTrackerOwner` and falls back to the Rust
    /// structure if there is no tracker owner, see `find_modification_tracker_owner`.
    Local,
    /// Depends on the Rust structure.
    RustStructure,
    /// Depends on both [`ResolveCacheDependency::Local`] and
    /// [`ResolveCacheDependency::RustStructure`]. It is not the same as any PSI change: for
    /// example, local changes of other functions don't invalidate the value.
    LocalAndRustStructure,
    /// Depends on any PSI change, not only in Rust files.
    AnyPsiChange,
}

fn get_or_create_map(slot: &Mutex<Option<Arc<ResolveMap>>>) -> Arc<ResolveMap> {
    slot.lock().get_or_insert_with(create_map).clone()
}

fn create_map() -> Arc<ResolveMap> {
    Arc::new(DashMap::with_capacity_and_hasher(100, FxBuildHasher))
}

const LOCAL_CACHE_KEY: CacheNs = CacheNs::new("LOCAL_CACHE_KEY");
const LOCAL_CACHE_KEY2: CacheNs = CacheNs::new("LOCAL_CACHE_KEY2");
