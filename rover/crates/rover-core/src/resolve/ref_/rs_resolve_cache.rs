//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsResolveCache.kt

use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use dashmap::DashMap;
use parking_lot::Mutex;
use rover_base::cancel::check_canceled_current;
use rover_base::ids::TreeId;
use rover_base::openapiext::Testmark;
use rover_base::stdext::{mark_stack, recursion_guard};
use rover_db::events::{FilesChanged, RustPsiChanged, RustStructureChanged};
use rover_db::index::SourceRootKind;
use rover_db::{CacheKey, CacheNs, Deps, RoverDb, drop_in_background};
use rover_syntax::generated::syntax_kind::SyntaxKind;
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::TreeOrigin;
use rover_syntax::token_set::TokenSet;
use rustc_hash::FxBuildHasher;

use crate::psi::element::PsiElement;
use crate::psi::ext::{RsModificationTrackerOwner, RsModificationTrackerOwnerExt};

type CachedValue = Arc<dyn Any + Send + Sync>;

struct ResolveMap {
    values: DashMap<NodeKey, CachedValue, FxBuildHasher>,
    /// The number of values, kept apart because [`DashMap::len`] locks every shard.
    len: AtomicUsize,
    /// The map is dropped once it holds more values.
    max_len: usize,
}

impl ResolveMap {
    fn new(values: DashMap<NodeKey, CachedValue, FxBuildHasher>, max_len: usize) -> ResolveMap {
        ResolveMap {
            values,
            len: AtomicUsize::new(0),
            max_len,
        }
    }

    fn get(&self, key: &NodeKey) -> Option<CachedValue> {
        self.values.get(key).map(|it| it.clone())
    }

    /// Inserts `value`, returning whether the map is full.
    fn insert(&self, key: NodeKey, value: CachedValue) -> bool {
        if self.values.insert(key, value).is_none() {
            return self.len.fetch_add(1, Ordering::Relaxed) >= self.max_len;
        }
        false
    }

    fn retain(&self, f: impl FnMut(&NodeKey, &mut CachedValue) -> bool) {
        self.values.retain(f);
        self.len.store(self.values.len(), Ordering::Relaxed);
    }
}

/// The bound of the number of values of each of the maps of [`RsResolveCache`] that are not
/// local to a [`RsModificationTrackerOwner`]: a full map is dropped, as if its dependency
/// changed.
const MAX_SHARED_MAP_LEN: usize = 200_000;

/// Memoized resolve results, inspired by the IntelliJ platform's `ResolveCache`. Unlike the
/// platform cache, which is invalidated on any PSI change, values are invalidated according to
/// their [`ResolveCacheDependency`], see `RsPsiManager::rust_structure_modification_tracker`.
pub struct RsResolveCache {
    /// Cleared on a Rust structure change.
    rust_structure_dependent_cache: Mutex<Option<Arc<ResolveMap>>>,
    /// The values of the references of dependencies, which depend on the Rust structure but
    /// never on workspace files: kept on changes of workspace files.
    deps_structure_dependent_cache: Mutex<Option<Arc<ResolveMap>>>,
    /// Cleared on any PSI change.
    any_psi_change_dependent_cache: Mutex<Option<Arc<ResolveMap>>>,
}

impl RsResolveCache {
    /// Creates the cache and subscribes it to the Rust structure and PSI change events of `db`.
    pub fn new(db: &RoverDb) -> Arc<RsResolveCache> {
        let cache = Arc::new(RsResolveCache {
            rust_structure_dependent_cache: Mutex::new(None),
            deps_structure_dependent_cache: Mutex::new(None),
            any_psi_change_dependent_cache: Mutex::new(None),
        });
        let events = db.events();
        events.subscribe::<RustStructureChanged>({
            let cache = Arc::downgrade(&cache);
            move |event| {
                if let Some(cache) = cache.upgrade() {
                    cache.on_rust_structure_changed(event);
                }
            }
        });
        events.subscribe::<FilesChanged>({
            let cache = Arc::downgrade(&cache);
            move |_| {
                if let Some(cache) = cache.upgrade() {
                    cache.on_any_psi_changed();
                }
            }
        });
        events.subscribe::<RustPsiChanged>({
            let cache = Arc::downgrade(&cache);
            move |event| {
                if let Some(cache) = cache.upgrade() {
                    cache.on_rust_psi_changed(event);
                }
            }
        });
        cache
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
        check_canceled_current();
        let dep = self.refine_dependency(db, key, dep);
        let map = self.get_cache_for(db, key, dep);
        let node_key = key.node_key();
        if let Some(cached) = map.get(&node_key).and_then(|it| downcast_cached(&it)) {
            return Some(cached);
        }
        let stamp = mark_stack();
        let result = recursion_guard(ResolveGuardKey(node_key), || resolver(key))?;
        if stamp.may_cache_now() {
            self.cache(&map, node_key, Arc::new(result.clone()));
        }
        Some(result)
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
        let dep = self.refine_dependency(db, key, dep);
        let map = self.get_cache_for(db, key, dep);
        let cached = map.get(&key.node_key())?;
        downcast_cached(&cached)
    }

    /// Elements of trees without change tracking (code fragments, injected code) depend on any
    /// PSI change.
    fn refine_dependency(
        &self,
        db: &RoverDb,
        key: &impl PsiElement,
        dep: ResolveCacheDependency,
    ) -> ResolveCacheDependency {
        if key.tree_id().is_physical() {
            return dep;
        }
        match key.syntax(db).origin() {
            TreeOrigin::MacroExpansion {
                file_id: Some(_), ..
            } => dep,
            _ => ResolveCacheDependency::AnyPsiChange,
        }
    }

    fn get_cache_for(
        &self,
        db: &RoverDb,
        element: &impl PsiElement,
        dep: ResolveCacheDependency,
    ) -> Arc<ResolveMap> {
        match dep {
            ResolveCacheDependency::Local | ResolveCacheDependency::LocalAndRustStructure => {
                let Some(owner) = element.find_modification_tracker_owner(db, false) else {
                    return self.rust_structure_dependent_cache(db, element.tree_id());
                };
                let local_revision = owner.modification_tracker(db).get();
                let (ns, deps) = if dep == ResolveCacheDependency::Local {
                    (LOCAL_CACHE_KEY, Deps::NONE)
                } else if is_dependency_tree(db, owner.tree_id()) {
                    (LOCAL_CACHE_KEY2, Deps::DEPS_STRUCTURE | Deps::CARGO)
                } else {
                    (LOCAL_CACHE_KEY2, Deps::RUST_STRUCTURE)
                };
                let key = CacheKey::new(ns, owner.node_key()).with_discriminator(local_revision);
                db.cached(key, deps, create_local_map)
            }
            ResolveCacheDependency::RustStructure => {
                self.rust_structure_dependent_cache(db, element.tree_id())
            }
            ResolveCacheDependency::AnyPsiChange => self.any_psi_change_dependent_cache(),
        }
    }

    fn cache(&self, map: &Arc<ResolveMap>, element: NodeKey, result: CachedValue) {
        let is_cached = map
            .get(&element)
            .is_some_and(|cached| Arc::ptr_eq(&cached, &result));
        if !is_cached && map.insert(element, result) {
            self.drop_full_map(map);
        }
    }

    fn drop_full_map(&self, map: &Arc<ResolveMap>) {
        for slot in [
            &self.rust_structure_dependent_cache,
            &self.deps_structure_dependent_cache,
            &self.any_psi_change_dependent_cache,
        ] {
            let mut slot = slot.lock();
            if slot.as_ref().is_some_and(|it| Arc::ptr_eq(it, map)) {
                tracing::debug!("dropping a full resolve cache of {} values", map.max_len);
                drop_in_background(slot.take());
                return;
            }
        }
    }

    /// The Rust structure dependent cache for the elements of `tree_id`.
    fn rust_structure_dependent_cache(&self, db: &RoverDb, tree_id: TreeId) -> Arc<ResolveMap> {
        if is_dependency_tree(db, tree_id) {
            get_or_create_map(&self.deps_structure_dependent_cache)
        } else {
            get_or_create_map(&self.rust_structure_dependent_cache)
        }
    }

    fn any_psi_change_dependent_cache(&self) -> Arc<ResolveMap> {
        get_or_create_map(&self.any_psi_change_dependent_cache)
    }

    fn on_rust_structure_changed(&self, event: &RustStructureChanged) {
        RsResolveCacheTestmarks::RUST_STRUCTURE_DEPENDENT_CACHE_CLEARED.hit();
        self.drop_structure_dependent_caches(event.in_workspace);
    }

    /// Drops the Rust structure dependent caches, except for the values of dependencies if
    /// only workspace files changed.
    fn drop_structure_dependent_caches(&self, in_workspace: bool) {
        drop_in_background(self.rust_structure_dependent_cache.lock().take());
        if !in_workspace {
            drop_in_background(self.deps_structure_dependent_cache.lock().take());
        }
    }

    fn on_any_psi_changed(&self) {
        drop_in_background(self.any_psi_change_dependent_cache.lock().take());
    }

    /// Drops the values of reference elements of the changed file from the Rust structure
    /// dependent cache: the file may have changed without a Rust structure change, so the
    /// cached values of its references may be stale. If the change moved nodes of the file,
    /// the values of all references may refer to stale nodes, so the cache is dropped.
    fn on_rust_psi_changed(&self, event: &RustPsiChanged) {
        RsResolveCacheTestmarks::REMOVE_CHANGED_ELEMENT.hit();
        // A structure modification is followed by `RustStructureChanged`, which drops the cache
        if event.is_structure_modification {
            return;
        }
        if event.moves_nodes {
            self.drop_structure_dependent_caches(event.in_workspace);
            return;
        }
        let tree_id = TreeId::from_file(event.file);
        for cache in [
            &self.rust_structure_dependent_cache,
            &self.deps_structure_dependent_cache,
        ] {
            let Some(map) = cache.lock().clone() else {
                continue;
            };
            map.retain(|key, _| {
                key.tree_id != tree_id || !REFERENCE_ELEMENT_KINDS.contains(key.ptr.raw_kind)
            });
        }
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

/// Whether `tree_id` is the tree of a file of a dependency: its elements only refer to
/// elements of dependencies, so their values stay valid when workspace files change.
fn is_dependency_tree(db: &RoverDb, tree_id: TreeId) -> bool {
    tree_id
        .file_id()
        .is_some_and(|file_id| db.source_root(file_id) == SourceRootKind::Library)
}

fn get_or_create_map(slot: &Mutex<Option<Arc<ResolveMap>>>) -> Arc<ResolveMap> {
    slot.lock().get_or_insert_with(create_map).clone()
}

fn create_map() -> Arc<ResolveMap> {
    Arc::new(ResolveMap::new(
        DashMap::with_hasher(FxBuildHasher),
        MAX_SHARED_MAP_LEN,
    ))
}

/// The shards of a map of the references of a single [`RsModificationTrackerOwner`].
///
/// There is a map per function body (per revision of the body), and few threads use one at a
/// time, so they must stay small: a map with the default sharding (four shards per core) takes
/// up to hundreds of kilobytes before the first value is inserted.
const LOCAL_MAP_SHARDS: usize = 4;

fn create_local_map() -> Arc<ResolveMap> {
    Arc::new(ResolveMap::new(
        DashMap::with_capacity_and_hasher_and_shard_amount(0, FxBuildHasher, LOCAL_MAP_SHARDS),
        usize::MAX,
    ))
}

const LOCAL_CACHE_KEY: CacheNs = CacheNs::new("LOCAL_CACHE_KEY");
const LOCAL_CACHE_KEY2: CacheNs = CacheNs::new("LOCAL_CACHE_KEY2");

/// Guards the resolution of an element against recursive requests, see
/// [`RsResolveCache::resolve_with_caching`].
#[derive(PartialEq)]
struct ResolveGuardKey(NodeKey);

fn downcast_cached<V: Clone + 'static>(value: &CachedValue) -> Option<V> {
    value.downcast_ref::<V>().cloned()
}

/// The kinds of elements implementing `RsReferenceElement`.
const REFERENCE_ELEMENT_KINDS: TokenSet = TokenSet::EMPTY
    .with(SyntaxKind::PATH.raw())
    .with(SyntaxKind::LIFETIME.raw())
    .with(SyntaxKind::PAT_BINDING.raw())
    .with(SyntaxKind::PAT_FIELD_FULL.raw())
    .with(SyntaxKind::EXTERN_CRATE_ITEM.raw())
    .with(SyntaxKind::MOD_DECL_ITEM.raw())
    .with(SyntaxKind::BINARY_OP.raw())
    .with(SyntaxKind::STRUCT_LITERAL_FIELD.raw())
    .with(SyntaxKind::LABEL.raw())
    .with(SyntaxKind::INDEX_EXPR.raw())
    .with(SyntaxKind::FIELD_LOOKUP.raw())
    .with(SyntaxKind::METHOD_CALL.raw())
    .with(SyntaxKind::MACRO_REFERENCE.raw())
    .with(SyntaxKind::MACRO_BODY_IDENT.raw())
    .with(SyntaxKind::MACRO_BODY_QUOTE_IDENT.raw());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_maps_allocate_nothing_up_front() {
        assert_eq!(create_local_map().values.capacity(), 0);
    }

    #[test]
    fn full_maps_are_dropped() {
        let cache = RsResolveCache {
            rust_structure_dependent_cache: Mutex::new(None),
            deps_structure_dependent_cache: Mutex::new(None),
            any_psi_change_dependent_cache: Mutex::new(None),
        };
        let map = Arc::new(ResolveMap::new(DashMap::with_hasher(FxBuildHasher), 2));
        *cache.deps_structure_dependent_cache.lock() = Some(map.clone());
        let key = |start: u32| {
            NodeKey::new(
                TreeId::from_file(rover_base::ids::FileId(1)),
                rover_syntax::ptr::SyntaxNodePtr {
                    raw_kind: SyntaxKind::PATH.raw(),
                    range: rover_base::text::TextRange::empty(start.into()),
                },
            )
        };
        let value = || -> CachedValue { Arc::new(1) };
        cache.cache(&map, key(0), value());
        cache.cache(&map, key(1), value());
        cache.cache(&map, key(1), value());
        assert!(cache.deps_structure_dependent_cache.lock().is_some());
        map.retain(|key, _| key.ptr.range.start() != 0.into());
        assert_eq!(map.len.load(Ordering::Relaxed), 1);
        cache.cache(&map, key(2), value());
        assert!(cache.deps_structure_dependent_cache.lock().is_some());
        cache.cache(&map, key(3), value());
        assert!(cache.deps_structure_dependent_cache.lock().is_none());
    }
}
