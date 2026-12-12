//! Ported from intellij-rust: src/main/kotlin/org/rust/openapiext/ProjectCache.kt

use std::any::{Any, type_name};
use std::fmt;
use std::hash::Hash;
use std::marker::PhantomData;
use std::ops::BitOr;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};

use dashmap::DashMap;
use parking_lot::{Mutex, RwLock};
use rayon::prelude::*;
use rover_base::ids::{CratePersistentId, FileId, TreeId};
use rover_base::openapiext::is_unit_test_mode;
use rover_base::stdext::{mark_stack, recursion_guard};
use rover_base::text::TextSize;
use rover_syntax::ptr::NodeKey;
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};

use crate::db::RoverDb;
use crate::preserved::PreservedCache;
use crate::relocate::{Relocate, TreeRelocation, with_resolver};
use crate::revision::DbRevisions;

/// The namespace of a cached value, the equivalent of the `Key` a `CachedValue` is stored
/// under. Namespaces are compared by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CacheNs(&'static str);

impl CacheNs {
    pub const fn new(name: &'static str) -> CacheNs {
        CacheNs(name)
    }

    pub const fn name(self) -> &'static str {
        self.0
    }
}

/// What a cached value is computed for. Node and tree owned values live in the partition of
/// their tree and are dropped together with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CacheOwner {
    Node(NodeKey),
    Tree(TreeId),
    Crate(CratePersistentId),
    Project,
}

impl CacheOwner {
    pub fn tree_id(self) -> Option<TreeId> {
        match self {
            CacheOwner::Node(key) => Some(key.tree_id),
            CacheOwner::Tree(tree_id) => Some(tree_id),
            CacheOwner::Crate(_) | CacheOwner::Project => None,
        }
    }
}

impl From<NodeKey> for CacheOwner {
    fn from(key: NodeKey) -> CacheOwner {
        CacheOwner::Node(key)
    }
}

impl From<TreeId> for CacheOwner {
    fn from(tree_id: TreeId) -> CacheOwner {
        CacheOwner::Tree(tree_id)
    }
}

impl From<FileId> for CacheOwner {
    fn from(file_id: FileId) -> CacheOwner {
        CacheOwner::Tree(TreeId::from_file(file_id))
    }
}

impl From<CratePersistentId> for CacheOwner {
    fn from(crate_id: CratePersistentId) -> CacheOwner {
        CacheOwner::Crate(crate_id)
    }
}

/// Identifies a cached value. Values of different namespaces, owners or discriminators never
/// collide, and every node scoped key carries the tree of its node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CacheKey {
    pub ns: CacheNs,
    pub owner: CacheOwner,
    /// Distinguishes several values of one namespace and owner, e.g. computed for different
    /// arguments.
    pub discriminator: u64,
}

impl CacheKey {
    pub fn new(ns: CacheNs, owner: impl Into<CacheOwner>) -> CacheKey {
        CacheKey {
            ns,
            owner: owner.into(),
            discriminator: 0,
        }
    }

    /// A key of a project-wide value.
    pub fn project(ns: CacheNs) -> CacheKey {
        CacheKey::new(ns, CacheOwner::Project)
    }

    pub fn with_discriminator(self, discriminator: u64) -> CacheKey {
        CacheKey {
            discriminator,
            ..self
        }
    }
}

bitflags::bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct DepsFlags: u8 {
        const GLOBAL = 1;
        const RUST_STRUCTURE = 1 << 1;
        const DEPS_STRUCTURE = 1 << 2;
        const PSI_ANY = 1 << 3;
        const CARGO = 1 << 4;
    }
}

/// The modification trackers a cached value depends on, the equivalent of the dependencies
/// of a `CachedValueProvider.Result`. A value is recomputed once any of them changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Deps {
    pub flags: DepsFlags,
    /// A tree whose contents the value depends on.
    pub tree: Option<TreeId>,
}

impl Deps {
    /// Only the tree of the cache key, if any: the value lives as long as its partition.
    pub const NONE: Deps = Deps::from_flags(DepsFlags::empty());
    pub const GLOBAL: Deps = Deps::from_flags(DepsFlags::GLOBAL);
    pub const RUST_STRUCTURE: Deps = Deps::from_flags(DepsFlags::RUST_STRUCTURE);
    pub const DEPS_STRUCTURE: Deps = Deps::from_flags(DepsFlags::DEPS_STRUCTURE);
    pub const PSI_ANY: Deps = Deps::from_flags(DepsFlags::PSI_ANY);
    pub const CARGO: Deps = Deps::from_flags(DepsFlags::CARGO);

    pub const fn from_flags(flags: DepsFlags) -> Deps {
        Deps { flags, tree: None }
    }

    pub const fn with_tree(self, tree: TreeId) -> Deps {
        Deps {
            flags: self.flags,
            tree: Some(tree),
        }
    }

    pub const fn union(self, other: Deps) -> Deps {
        Deps {
            flags: self.flags.union(other.flags),
            tree: match self.tree {
                Some(tree) => Some(tree),
                None => other.tree,
            },
        }
    }
}

impl BitOr for Deps {
    type Output = Deps;

    fn bitor(self, rhs: Deps) -> Deps {
        self.union(rhs)
    }
}

/// Bounds the number of cached values; once a bound is exceeded, the least recently used
/// quarter of the values (or of the ephemeral trees with values) is dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheConfig {
    pub max_global_entries: usize,
    pub max_entries_per_tree: usize,
    /// Bounds the values of all trees together: once it is exceeded, the least recently used
    /// trees are dropped until a quarter of the values is.
    pub max_total_tree_entries: usize,
    /// Ephemeral trees (copies of files made for completion, code fragments, trees of the PSI
    /// factory and of macro expansions) are never changed, so nothing drops their values when
    /// they are not used anymore unless their owner does it with [`CacheStorage::drop_tree`].
    pub max_ephemeral_trees: usize,
}

impl Default for CacheConfig {
    fn default() -> CacheConfig {
        CacheConfig {
            max_global_entries: 100_000,
            max_entries_per_tree: 50_000,
            max_total_tree_entries: 150_000,
            max_ephemeral_trees: 8192,
        }
    }
}

type AnyValue = Box<dyn Any + Send + Sync>;

/// Moves a value of a known type to the reparsed tree of its file.
type RelocateFn = fn(&(dyn Any + Send + Sync), &TreeRelocation) -> Option<AnyValue>;

fn relocate_value<T: Relocate + Send + Sync + 'static>(
    value: &(dyn Any + Send + Sync),
    relocation: &TreeRelocation,
) -> Option<AnyValue> {
    let value = value.downcast_ref::<T>()?.relocate(relocation)?;
    Some(Box::new(value))
}

struct CacheEntry {
    value: AnyValue,
    deps: Deps,
    stamp: u64,
    last_access: AtomicU64,
    relocate: Option<RelocateFn>,
}

#[derive(Default)]
struct FileCaches {
    entries: FxHashMap<CacheKey, CacheEntry>,
    last_access: AtomicU64,
}

/// `CachedValue` storage: one partition per tree for node and tree scoped keys, so that a
/// changed file or a dropped ephemeral tree frees its values at once, and a global map for
/// crate and project scoped keys.
#[derive(Default)]
pub struct CacheStorage {
    trees: DashMap<TreeId, FileCaches, FxBuildHasher>,
    /// The ephemeral trees made from nodes of a tree, like the files injected into its doc
    /// comments or the expansions of its macro calls, by the tree and the node: they are made
    /// anew for every change of the tree, so their values go with the values of the tree, and
    /// with those of the tree made from the same node before.
    derived_trees: DashMap<TreeId, FxHashMap<NodeKey, TreeId>, FxBuildHasher>,
    global: DashMap<CacheKey, CacheEntry, FxBuildHasher>,
    /// The number of partitions of ephemeral trees, see [`CacheConfig::max_ephemeral_trees`].
    ephemeral_trees: AtomicUsize,
    /// The number of values of all trees, see [`CacheConfig::max_total_tree_entries`].
    tree_entries: AtomicUsize,
    clock: AtomicU64,
    config: RwLock<CacheConfig>,
    preserved: PreservedCache,
}

impl CacheStorage {
    pub fn new() -> CacheStorage {
        CacheStorage::default()
    }

    /// The values that outlive the changes of their trees, see [`PreservedCache`].
    pub fn preserved(&self) -> &PreservedCache {
        &self.preserved
    }

    pub fn config(&self) -> CacheConfig {
        *self.config.read()
    }

    pub fn set_config(&self, config: CacheConfig) {
        *self.config.write() = config;
    }

    /// The cached value of `key` if it is still valid, otherwise the result of `compute`,
    /// which is cached unless it observed a prevented recursion. `compute` runs without any
    /// cache lock held, so it may query other cached values.
    pub fn get_or_compute<T>(
        &self,
        revisions: &DbRevisions,
        key: CacheKey,
        deps: Deps,
        compute: impl FnOnce() -> T,
    ) -> T
    where
        T: Clone + Send + Sync + 'static,
    {
        self.get_or_compute_impl(revisions, key, deps, None, compute)
    }

    /// Like [`CacheStorage::get_or_compute`], but a value cached for a node is moved to the
    /// reparsed tree instead of being dropped when its file changes without touching the node
    /// and without changing any dependency, see [`CacheStorage::relocate_tree`].
    pub fn get_or_compute_relocatable<T>(
        &self,
        revisions: &DbRevisions,
        key: CacheKey,
        deps: Deps,
        compute: impl FnOnce() -> T,
    ) -> T
    where
        T: Relocate + Clone + Send + Sync + 'static,
    {
        self.get_or_compute_impl(revisions, key, deps, Some(relocate_value::<T>), compute)
    }

    fn get_or_compute_impl<T>(
        &self,
        revisions: &DbRevisions,
        key: CacheKey,
        deps: Deps,
        relocate: Option<RelocateFn>,
        compute: impl FnOnce() -> T,
    ) -> T
    where
        T: Clone + Send + Sync + 'static,
    {
        if let Some(value) = self.get(revisions, &key) {
            return value;
        }
        let stamp = stamp(revisions, &key, deps);
        let stack = mark_stack();
        let value = compute();
        if stack.may_cache_now() {
            self.insert(key, deps, stamp, relocate, Box::new(value.clone()));
        }
        value
    }

    /// Like [`CacheStorage::get_or_compute`], but a cached value `is_valid` rejects is
    /// computed again and replaced.
    pub fn get_or_compute_validated<T>(
        &self,
        revisions: &DbRevisions,
        key: CacheKey,
        deps: Deps,
        is_valid: impl FnOnce(&T) -> bool,
        compute: impl FnOnce() -> T,
    ) -> T
    where
        T: Clone + Send + Sync + 'static,
    {
        if let Some(value) = self.get(revisions, &key)
            && is_valid(&value)
        {
            return value;
        }
        let stamp = stamp(revisions, &key, deps);
        let stack = mark_stack();
        let value = compute();
        if stack.may_cache_now() {
            self.insert(key, deps, stamp, None, Box::new(value.clone()));
        }
        value
    }

    /// Like [`CacheStorage::get_or_compute`], but returns `None` instead of recursing into
    /// the computation of `key` while it is already running on this thread.
    pub fn get_or_compute_preventing_recursion<T>(
        &self,
        revisions: &DbRevisions,
        key: CacheKey,
        deps: Deps,
        compute: impl FnOnce() -> T,
    ) -> Option<T>
    where
        T: Clone + Send + Sync + 'static,
    {
        if let Some(value) = self.get(revisions, &key) {
            return Some(value);
        }
        recursion_guard(key, || self.get_or_compute(revisions, key, deps, compute))
    }

    /// The cached value of `key` if it is still valid.
    pub fn get<T>(&self, revisions: &DbRevisions, key: &CacheKey) -> Option<T>
    where
        T: Clone + Send + Sync + 'static,
    {
        let read = |entry: &CacheEntry, partition_access: Option<&AtomicU64>| -> Option<T> {
            if entry.stamp != stamp(revisions, key, entry.deps) {
                return None;
            }
            let Some(value) = entry.value.downcast_ref::<T>() else {
                tracing::error!("cached value {:?} is read as {}", key.ns, type_name::<T>());
                return None;
            };
            let tick = self.tick();
            entry.last_access.store(tick, Ordering::Relaxed);
            if let Some(access) = partition_access {
                access.store(tick, Ordering::Relaxed);
            }
            Some(value.clone())
        };
        match key.owner.tree_id() {
            Some(tree_id) => {
                let caches = self.trees.get(&tree_id)?;
                read(caches.entries.get(key)?, Some(&caches.last_access))
            }
            None => read(&*self.global.get(key)?, None),
        }
    }

    fn insert(
        &self,
        key: CacheKey,
        deps: Deps,
        stamp: u64,
        relocate: Option<RelocateFn>,
        value: AnyValue,
    ) {
        let entry = CacheEntry {
            value,
            deps,
            stamp,
            last_access: AtomicU64::new(self.tick()),
            relocate,
        };
        let config = self.config();
        match key.owner.tree_id() {
            Some(tree_id) => {
                let mut is_new_ephemeral_tree = false;
                {
                    let mut caches = self.trees.entry(tree_id).or_insert_with(|| {
                        is_new_ephemeral_tree = !tree_id.is_physical();
                        FileCaches::default()
                    });
                    caches
                        .last_access
                        .store(entry.last_access.load(Ordering::Relaxed), Ordering::Relaxed);
                    let len = caches.entries.len();
                    caches.entries.insert(key, entry);
                    if caches.entries.len() > config.max_entries_per_tree {
                        evict_least_recently_used(&mut caches.entries, config.max_entries_per_tree);
                    }
                    self.add_tree_entries(len, caches.entries.len());
                }
                if is_new_ephemeral_tree
                    && self.ephemeral_trees.fetch_add(1, Ordering::Relaxed)
                        >= config.max_ephemeral_trees
                {
                    self.evict_ephemeral_trees(config.max_ephemeral_trees);
                }
                if self.tree_entries.load(Ordering::Relaxed) > config.max_total_tree_entries {
                    self.evict_trees(config.max_total_tree_entries);
                }
            }
            None => {
                self.global.insert(key, entry);
                if self.global.len() > config.max_global_entries {
                    self.evict_global(config.max_global_entries);
                }
            }
        }
    }

    fn evict_global(&self, max_entries: usize) {
        let mut accesses: Vec<(u64, CacheKey)> = self
            .global
            .iter()
            .map(|entry| (entry.last_access.load(Ordering::Relaxed), *entry.key()))
            .collect();
        let excess = accesses.len().saturating_sub(eviction_target(max_entries));
        if excess == 0 {
            return;
        }
        accesses.select_nth_unstable_by_key(excess - 1, |(access, _)| *access);
        for (_, key) in &accesses[..excess] {
            self.global.remove(key);
        }
    }

    /// Accounts for a change of the number of values of a tree from `old` to `new`.
    fn add_tree_entries(&self, old: usize, new: usize) {
        if new >= old {
            self.tree_entries.fetch_add(new - old, Ordering::Relaxed);
        } else {
            self.remove_tree_entries(old - new);
        }
    }

    fn remove_tree_entries(&self, count: usize) {
        let _ = self
            .tree_entries
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |entries| {
                Some(entries.saturating_sub(count))
            });
    }

    /// Drops the least recently used trees until at most a quarter less than `max_entries`
    /// values are left.
    fn evict_trees(&self, max_entries: usize) {
        let mut accesses: Vec<(u64, TreeId, usize)> = self
            .trees
            .iter()
            .map(|caches| {
                (
                    caches.last_access.load(Ordering::Relaxed),
                    *caches.key(),
                    caches.entries.len(),
                )
            })
            .collect();
        let total: usize = accesses.iter().map(|(_, _, len)| len).sum();
        let target = eviction_target(max_entries);
        if total <= target {
            self.tree_entries.store(total, Ordering::Relaxed);
            return;
        }
        accesses.sort_unstable_by_key(|(access, _, _)| *access);
        let mut excess = total - target;
        let mut evicted = Vec::new();
        // The most recently used tree is kept even if it alone exceeds the bound.
        for (_, tree_id, _) in &accesses[..accesses.len() - 1] {
            if excess == 0 {
                break;
            }
            let Some((_, caches)) = self.trees.remove(tree_id) else {
                continue;
            };
            excess = excess.saturating_sub(caches.entries.len());
            self.remove_tree_entries(caches.entries.len());
            if !tree_id.is_physical() {
                self.remove_ephemeral_tree();
            }
            evicted.push(caches);
            self.drop_derived_trees(*tree_id);
        }
        drop_in_background(evicted);
    }

    fn remove_ephemeral_tree(&self) {
        let _ = self
            .ephemeral_trees
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |count| {
                Some(count.saturating_sub(1))
            });
    }

    fn evict_ephemeral_trees(&self, max_trees: usize) {
        let mut accesses: Vec<(u64, TreeId)> = self
            .trees
            .iter()
            .filter(|caches| !caches.key().is_physical())
            .map(|caches| (caches.last_access.load(Ordering::Relaxed), *caches.key()))
            .collect();
        let excess = accesses.len().saturating_sub(eviction_target(max_trees));
        if excess > 0 {
            accesses.select_nth_unstable_by_key(excess - 1, |(access, _)| *access);
            for (_, tree_id) in &accesses[..excess] {
                if let Some((_, caches)) = self.trees.remove(tree_id) {
                    self.remove_tree_entries(caches.entries.len());
                }
            }
        }
        self.ephemeral_trees
            .store(accesses.len() - excess, Ordering::Relaxed);
        for (_, tree_id) in &accesses[..excess] {
            self.drop_derived_trees(*tree_id);
        }
    }

    fn tick(&self) -> u64 {
        self.clock.fetch_add(1, Ordering::Relaxed)
    }

    /// Records that the ephemeral tree `derived` is made from the node `owner`, so that its
    /// values are dropped with the values of the tree of `owner` (by
    /// [`CacheStorage::drop_tree`], [`CacheStorage::relocate_tree`] or an eviction). The values
    /// of the tree made from `owner` before are dropped now.
    pub fn add_derived_tree(&self, owner: NodeKey, derived: TreeId) {
        debug_assert!(!derived.is_physical());
        let replaced = self
            .derived_trees
            .entry(owner.tree_id)
            .or_default()
            .insert(owner, derived);
        if let Some(replaced) = replaced.filter(|it| *it != derived) {
            self.drop_tree(replaced);
        }
    }

    fn drop_derived_trees(&self, tree_id: TreeId) {
        if let Some((_, derived)) = self.derived_trees.remove(&tree_id) {
            for tree_id in derived.into_values() {
                self.drop_tree(tree_id);
            }
        }
    }

    /// Drops all values owned by nodes of `tree_id` or by the tree itself, and those of the
    /// trees derived from it.
    pub fn drop_tree(&self, tree_id: TreeId) {
        self.drop_derived_trees(tree_id);
        let Some((_, caches)) = self.trees.remove(&tree_id) else {
            return;
        };
        self.remove_tree_entries(caches.entries.len());
        if !tree_id.is_physical() {
            self.remove_ephemeral_tree();
        }
        drop_in_background(caches);
    }

    /// Drops the values of the tree of `relocation` like [`CacheStorage::drop_tree`], except
    /// for the valid relocatable values cached for nodes the change of the tree left
    /// untouched, which are moved to the new tree. The relocated values stay valid across the
    /// revision changes described by `shift`, and only as long as their other dependencies
    /// stay the same. The values of the trees derived from the tree are dropped.
    pub fn relocate_tree(
        &self,
        revisions: &DbRevisions,
        relocation: &TreeRelocation,
        shift: &RelocationShift,
    ) {
        let tree_id = relocation.tree_id();
        self.drop_derived_trees(tree_id);
        let Some((_, caches)) = self.trees.remove(&tree_id) else {
            return;
        };
        self.remove_tree_entries(caches.entries.len());
        let relocate_entry = |(key, entry): (CacheKey, CacheEntry)| {
            let new_entry = entry.relocate.and_then(|relocate| {
                let CacheOwner::Node(node) = key.owner else {
                    return None;
                };
                if entry.stamp != stamp(revisions, &key, entry.deps) {
                    return None;
                }
                let node = relocation.relocate_owner(node)?;
                let value = relocate(&*entry.value, relocation)?;
                let key = CacheKey {
                    owner: CacheOwner::Node(node),
                    ..key
                };
                let entry = CacheEntry {
                    value,
                    deps: entry.deps,
                    stamp: entry.stamp.wrapping_add(shift.of(entry.deps)),
                    last_access: AtomicU64::new(entry.last_access.load(Ordering::Relaxed)),
                    relocate: entry.relocate,
                };
                Some((key, entry))
            });
            (new_entry, entry.value)
        };
        let mut entries: Vec<(CacheKey, CacheEntry)> = caches.entries.into_iter().collect();
        // Values of nearby nodes, relocated one after another, refer to nearby nodes
        entries.sort_unstable_by_key(|(key, _)| match key.owner {
            CacheOwner::Node(node) => node.ptr.range.start(),
            _ => TextSize::ZERO,
        });
        let new_root = relocation.new_root();
        let relocate_entries = |entries: Vec<(CacheKey, CacheEntry)>| {
            with_resolver(new_root, || {
                entries.into_iter().map(relocate_entry).collect::<Vec<_>>()
            })
        };
        let results: Vec<_> = if entries.len() < PARALLEL_RELOCATION_THRESHOLD {
            relocate_entries(entries)
        } else {
            relocation_pool().install(|| {
                entries
                    .into_par_iter()
                    .chunks(RELOCATION_CHUNK)
                    .flat_map_iter(relocate_entries)
                    .collect()
            })
        };
        let mut relocated = FileCaches::default();
        let mut stale = Vec::with_capacity(results.len());
        for (new_entry, value) in results {
            if let Some((key, entry)) = new_entry {
                relocated.entries.insert(key, entry);
            }
            stale.push(value);
        }
        drop_in_background(stale);
        if !relocated.entries.is_empty() {
            self.tree_entries
                .fetch_add(relocated.entries.len(), Ordering::Relaxed);
            self.trees.insert(tree_id, relocated);
        }
    }

    pub fn clear(&self) {
        self.trees.clear();
        self.derived_trees.clear();
        self.global.clear();
        self.preserved.clear();
        self.ephemeral_trees.store(0, Ordering::Relaxed);
        self.tree_entries.store(0, Ordering::Relaxed);
    }

    pub fn tree_entry_count(&self, tree_id: TreeId) -> usize {
        self.trees
            .get(&tree_id)
            .map_or(0, |caches| caches.entries.len())
    }

    pub fn tree_count(&self) -> usize {
        self.trees.len()
    }

    pub fn ephemeral_tree_count(&self) -> usize {
        self.trees
            .iter()
            .filter(|caches| !caches.key().is_physical())
            .count()
    }

    pub fn global_entry_count(&self) -> usize {
        self.global.len()
    }
}

impl fmt::Debug for CacheStorage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CacheStorage")
            .field("trees", &self.trees.len())
            .field("global", &self.global.len())
            .finish()
    }
}

/// The number of cached values of a tree from which on they are relocated in parallel.
const PARALLEL_RELOCATION_THRESHOLD: usize = 256;

/// The number of cached values relocated one after another on a thread.
const RELOCATION_CHUNK: usize = 64;

/// The threads relocating cached values while the writer that changed a file waits: apart
/// from the global pool, which may be busy with long background work.
fn relocation_pool() -> &'static rayon::ThreadPool {
    static POOL: LazyLock<rayon::ThreadPool> = LazyLock::new(|| {
        let threads = std::thread::available_parallelism().map_or(1, |it| it.get().min(8));
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|index| format!("rover-relocate-{index}"))
            .build()
            .expect("failed to start the relocation threads")
    });
    &POOL
}

/// Drops `value` on a thread of the global thread pool: dropping large caches and trees takes
/// long enough to delay the writer that discards them.
pub fn drop_in_background<T: Send + 'static>(value: T) {
    if is_unit_test_mode() {
        drop(value);
    } else {
        rayon::spawn(move || drop(value));
    }
}

fn eviction_target(max_entries: usize) -> usize {
    max_entries - max_entries / 4
}

fn evict_least_recently_used(entries: &mut FxHashMap<CacheKey, CacheEntry>, max_entries: usize) {
    let excess = entries.len().saturating_sub(eviction_target(max_entries));
    if excess == 0 {
        return;
    }
    let mut accesses: Vec<(u64, CacheKey)> = entries
        .iter()
        .map(|(key, entry)| (entry.last_access.load(Ordering::Relaxed), *key))
        .collect();
    accesses.select_nth_unstable_by_key(excess - 1, |(access, _)| *access);
    for (_, key) in &accesses[..excess] {
        entries.remove(key);
    }
}

/// A number that grows whenever any tracker in `deps` or the content of a tree the value
/// depends on changes. All trackers are monotonic, so a sum of them is too.
pub(crate) fn stamp(revisions: &DbRevisions, key: &CacheKey, deps: Deps) -> u64 {
    let flags = deps.flags;
    let mut stamp = 0u64;
    let mut add = |flag: DepsFlags, rev: u64| {
        if flags.contains(flag) {
            stamp = stamp.wrapping_add(rev);
        }
    };
    add(DepsFlags::GLOBAL, revisions.global_rev().0);
    add(
        DepsFlags::RUST_STRUCTURE,
        revisions.rust_structure_stamp().0,
    );
    add(
        DepsFlags::DEPS_STRUCTURE,
        revisions.deps_structure_stamp().0,
    );
    add(DepsFlags::PSI_ANY, revisions.psi_rev().0);
    add(DepsFlags::CARGO, revisions.cargo_rev().0);
    let owner_tree = key.owner.tree_id();
    for tree in [owner_tree, deps.tree.filter(|it| Some(*it) != owner_tree)]
        .into_iter()
        .flatten()
    {
        if let Some(file_id) = tree.file_id() {
            stamp = stamp.wrapping_add(revisions.file_content_rev(file_id).0);
        }
    }
    stamp
}

static REGISTERED_PROJECT_CACHES: LazyLock<Mutex<FxHashSet<&'static str>>> =
    LazyLock::new(Default::default);

/// How the revisions a value relocated to the reparsed tree of an edited file depends on
/// change with the edit: the content revision of the file, and the layout revisions bumped
/// because the edit moved nodes (see [`DbRevisions::rust_structure_stamp`]), which only
/// affect a relocated value if no other file's nodes moved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RelocationShift {
    pub content: u64,
    pub rust_layout: u64,
    pub deps_layout: u64,
}

impl RelocationShift {
    fn of(&self, deps: Deps) -> u64 {
        let mut shift = self.content;
        if deps.flags.contains(DepsFlags::RUST_STRUCTURE) {
            shift = shift.wrapping_add(self.rust_layout);
        }
        if deps.flags.contains(DepsFlags::DEPS_STRUCTURE) {
            shift = shift.wrapping_add(self.deps_layout);
        }
        shift
    }
}

/// A per-database concurrent map that is dropped whenever its dependency changes, by default
/// the Rust structure. Keep instances in statics: every cache name may only be registered
/// once.
pub struct ProjectCache<T, R> {
    ns: CacheNs,
    dependency: Deps,
    _marker: PhantomData<fn(T) -> R>,
}

impl<T, R> ProjectCache<T, R>
where
    T: Eq + Hash + Send + Sync + 'static,
    R: Clone + Send + Sync + 'static,
{
    pub fn new(cache_name: &'static str) -> ProjectCache<T, R> {
        ProjectCache::with_dependency(cache_name, Deps::RUST_STRUCTURE)
    }

    pub fn with_dependency(cache_name: &'static str, dependency: Deps) -> ProjectCache<T, R> {
        if !REGISTERED_PROJECT_CACHES.lock().insert(cache_name) {
            tracing::error!(
                "ProjectCache `{cache_name}` is already registered. Make sure ProjectCache is static."
            );
        }
        ProjectCache {
            ns: CacheNs::new(cache_name),
            dependency,
            _marker: PhantomData,
        }
    }

    pub fn get_or_put(&self, db: &RoverDb, key: T, default_value: impl FnOnce() -> R) -> R {
        let cache: Arc<DashMap<T, R, FxBuildHasher>> =
            db.cached(CacheKey::project(self.ns), self.dependency, || {
                Arc::new(DashMap::default())
            });
        if let Some(value) = cache.get(&key) {
            return value.clone();
        }
        let value = default_value();
        cache.entry(key).or_insert(value).clone()
    }
}

impl<T, R> fmt::Debug for ProjectCache<T, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProjectCache")
            .field("name", &self.ns.name())
            .field("dependency", &self.dependency)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use rover_base::text::{TextRange, TextSize};
    use rover_syntax::green::RawSyntaxKind;
    use rover_syntax::ptr::SyntaxNodePtr;

    use super::*;

    const NS: CacheNs = CacheNs::new("test");

    fn node(file: u32, start: u32) -> NodeKey {
        NodeKey::new(
            TreeId::from_file(FileId(file)),
            SyntaxNodePtr {
                raw_kind: RawSyntaxKind(1),
                range: TextRange::new(TextSize::new(start), TextSize::new(start + 5)),
            },
        )
    }

    #[test]
    fn values_are_partitioned_by_tree() {
        let revisions = DbRevisions::new();
        let storage = CacheStorage::new();
        let a = CacheKey::new(NS, node(1, 0));
        let b = CacheKey::new(NS, node(2, 0));
        assert_eq!(storage.get_or_compute(&revisions, a, Deps::NONE, || 1), 1);
        assert_eq!(storage.get_or_compute(&revisions, b, Deps::NONE, || 2), 2);
        assert_eq!(storage.get_or_compute(&revisions, a, Deps::NONE, || 3), 1);
        assert_eq!(storage.tree_count(), 2);
        storage.drop_tree(TreeId::from_file(FileId(1)));
        assert_eq!(storage.get_or_compute(&revisions, a, Deps::NONE, || 4), 4);
        assert_eq!(storage.get_or_compute(&revisions, b, Deps::NONE, || 5), 2);
    }

    #[test]
    fn rejected_values_are_replaced() {
        let revisions = DbRevisions::new();
        let storage = CacheStorage::new();
        let key = CacheKey::new(NS, node(1, 0));
        let compute = |valid: i32, value: i32| {
            storage.get_or_compute_validated(
                &revisions,
                key,
                Deps::NONE,
                |it| *it == valid,
                || value,
            )
        };
        assert_eq!(compute(1, 1), 1);
        assert_eq!(compute(1, 2), 1);
        assert_eq!(compute(3, 3), 3);
        assert_eq!(compute(3, 4), 3);
        assert_eq!(storage.tree_entry_count(TreeId::from_file(FileId(1))), 1);
    }

    #[test]
    fn deps_invalidate_values() {
        let revisions = DbRevisions::new();
        let storage = CacheStorage::new();
        let structural = CacheKey::project(NS);
        let psi = CacheKey::project(NS).with_discriminator(1);
        let tree = CacheKey::project(NS).with_discriminator(2);
        let file = FileId(9);
        let compute = |key, deps, value| storage.get_or_compute(&revisions, key, deps, || value);
        compute(structural, Deps::RUST_STRUCTURE, 1);
        compute(psi, Deps::PSI_ANY, 1);
        compute(tree, Deps::NONE.with_tree(TreeId::from_file(file)), 1);

        revisions.bump_psi();
        assert_eq!(compute(structural, Deps::RUST_STRUCTURE, 2), 1);
        assert_eq!(compute(psi, Deps::PSI_ANY, 2), 2);
        assert_eq!(
            compute(tree, Deps::NONE.with_tree(TreeId::from_file(file)), 2),
            1
        );

        revisions.bump_rust_structure(true);
        assert_eq!(compute(structural, Deps::RUST_STRUCTURE, 3), 3);

        let rev = revisions.bump_global();
        revisions.record_file_change(file, rev, false);
        assert_eq!(
            compute(tree, Deps::NONE.with_tree(TreeId::from_file(file)), 3),
            3
        );
    }

    #[test]
    fn values_computed_during_prevented_recursion_are_not_cached() {
        let revisions = DbRevisions::new();
        let storage = CacheStorage::new();
        let outer = CacheKey::project(NS);
        let inner = CacheKey::project(NS).with_discriminator(1);
        let calls = Cell::new(0);
        let result =
            storage.get_or_compute_preventing_recursion(&revisions, outer, Deps::NONE, || {
                storage.get_or_compute(&revisions, inner, Deps::NONE, || {
                    calls.set(calls.get() + 1);
                    storage
                        .get_or_compute_preventing_recursion(&revisions, outer, Deps::NONE, || 0)
                        .unwrap_or(-1)
                })
            });
        assert_eq!(result, Some(-1));
        assert_eq!(storage.global_entry_count(), 0);
        storage.get_or_compute(&revisions, inner, Deps::NONE, || {
            calls.set(calls.get() + 1);
            7
        });
        assert_eq!(calls.get(), 2);
        assert_eq!(storage.get(&revisions, &inner), Some(7));
    }

    #[test]
    fn soft_eviction() {
        let revisions = DbRevisions::new();
        let storage = CacheStorage::new();
        storage.set_config(CacheConfig {
            max_global_entries: 8,
            max_entries_per_tree: 4,
            ..CacheConfig::default()
        });
        let hot = CacheKey::project(NS);
        storage.get_or_compute(&revisions, hot, Deps::NONE, || 0u64);
        for discriminator in 1..=8 {
            storage.get::<u64>(&revisions, &hot).unwrap();
            let key = CacheKey::project(NS).with_discriminator(discriminator);
            storage.get_or_compute(&revisions, key, Deps::NONE, || discriminator);
        }
        assert_eq!(storage.global_entry_count(), 6);
        assert_eq!(storage.get::<u64>(&revisions, &hot), Some(0));

        for start in 0..5 {
            storage.get_or_compute(
                &revisions,
                CacheKey::new(NS, node(1, start)),
                Deps::NONE,
                || 0,
            );
        }
        assert_eq!(storage.tree_entry_count(TreeId::from_file(FileId(1))), 3);
    }

    #[test]
    fn total_tree_entries_are_bounded() {
        let revisions = DbRevisions::new();
        let storage = CacheStorage::new();
        storage.set_config(CacheConfig {
            max_total_tree_entries: 8,
            ..CacheConfig::default()
        });
        let compute = |file: u32, start: u32| {
            storage.get_or_compute(
                &revisions,
                CacheKey::new(NS, node(file, start)),
                Deps::NONE,
                || start,
            )
        };
        for start in 0..3 {
            compute(1, start);
        }
        for file in 2..=4 {
            compute(file, 0);
            compute(file, 1);
            // File 1 stays the most recently used one
            assert_eq!(
                storage.get::<u32>(&revisions, &CacheKey::new(NS, node(1, 2))),
                Some(2)
            );
        }
        assert_eq!(storage.tree_entry_count(TreeId::from_file(FileId(1))), 3);
        assert_eq!(storage.tree_entry_count(TreeId::from_file(FileId(2))), 0);
        assert_eq!(storage.tree_entry_count(TreeId::from_file(FileId(3))), 0);
        assert_eq!(storage.tree_entry_count(TreeId::from_file(FileId(4))), 2);
        assert_eq!(storage.tree_entries.load(Ordering::Relaxed), 5);

        storage.drop_tree(TreeId::from_file(FileId(1)));
        assert_eq!(storage.tree_entries.load(Ordering::Relaxed), 2);
        storage.clear();
        assert_eq!(storage.tree_entries.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn ephemeral_trees_are_bounded() {
        let revisions = DbRevisions::new();
        let storage = CacheStorage::new();
        storage.set_config(CacheConfig {
            max_ephemeral_trees: 8,
            ..CacheConfig::default()
        });
        let key = |tree_id: TreeId| {
            CacheKey::new(
                NS,
                NodeKey::new(
                    tree_id,
                    SyntaxNodePtr {
                        raw_kind: RawSyntaxKind(1),
                        range: TextRange::new(TextSize::new(0), TextSize::new(1)),
                    },
                ),
            )
        };
        let physical = TreeId::from_file(FileId(1));
        storage.get_or_compute(&revisions, key(physical), Deps::NONE, || 0);
        let hot = TreeId::next_ephemeral();
        storage.get_or_compute(&revisions, key(hot), Deps::NONE, || 0);
        let mut trees = Vec::new();
        for value in 1..=100 {
            assert_eq!(storage.get::<i32>(&revisions, &key(hot)), Some(0));
            let tree_id = TreeId::next_ephemeral();
            storage.get_or_compute(&revisions, key(tree_id), Deps::NONE, || value);
            trees.push(tree_id);
            assert!(storage.ephemeral_tree_count() <= 8);
        }
        assert_eq!(storage.get::<i32>(&revisions, &key(hot)), Some(0));
        assert_eq!(storage.get::<i32>(&revisions, &key(trees[99])), Some(100));
        assert_eq!(storage.get::<i32>(&revisions, &key(trees[0])), None);
        assert_eq!(storage.get::<i32>(&revisions, &key(physical)), Some(0));

        storage.drop_tree(trees[99]);
        storage.drop_tree(hot);
        let remaining = storage.ephemeral_tree_count();
        for _ in 0..8 - remaining {
            let tree_id = TreeId::next_ephemeral();
            storage.get_or_compute(&revisions, key(tree_id), Deps::NONE, || 0);
        }
        assert_eq!(storage.ephemeral_tree_count(), 8);
    }

    #[test]
    fn derived_trees_go_with_their_owners() {
        let revisions = DbRevisions::new();
        let storage = CacheStorage::new();
        let owned = |tree_id: TreeId| {
            let key = CacheKey::new(NS, tree_id);
            storage.get_or_compute(&revisions, key, Deps::NONE, || 1);
            tree_id
        };
        let has_values = |tree_id: TreeId| storage.tree_entry_count(tree_id) > 0;
        let host = TreeId::from_file(FileId(1));
        let a = node(1, 0);
        let b = node(1, 10);
        storage.get_or_compute(&revisions, CacheKey::new(NS, a), Deps::NONE, || 0);
        let from_a = owned(TreeId::next_ephemeral());
        let from_b = owned(TreeId::next_ephemeral());
        let nested = owned(TreeId::next_ephemeral());
        storage.add_derived_tree(a, from_a);
        storage.add_derived_tree(b, from_b);
        storage.add_derived_tree(
            NodeKey::new(
                from_a,
                SyntaxNodePtr {
                    raw_kind: RawSyntaxKind(1),
                    range: TextRange::default(),
                },
            ),
            nested,
        );

        storage.add_derived_tree(a, from_a);
        assert!(has_values(from_a) && has_values(nested));
        let again_from_a = owned(TreeId::next_ephemeral());
        storage.add_derived_tree(a, again_from_a);
        assert!(!has_values(from_a) && !has_values(nested));
        assert!(has_values(again_from_a) && has_values(from_b));
        assert_eq!(storage.ephemeral_tree_count(), 2);

        storage.drop_tree(host);
        assert!(!has_values(again_from_a) && !has_values(from_b));
        assert_eq!(storage.ephemeral_tree_count(), 0);
        assert_eq!(storage.ephemeral_trees.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn mismatched_types_are_recomputed() {
        let revisions = DbRevisions::new();
        let storage = CacheStorage::new();
        let key = CacheKey::project(NS);
        storage.get_or_compute(&revisions, key, Deps::NONE, || 1u32);
        assert_eq!(
            storage.get_or_compute(&revisions, key, Deps::NONE, || "text"),
            "text"
        );
    }
}
