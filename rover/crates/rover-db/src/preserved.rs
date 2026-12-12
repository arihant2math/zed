//! Values keyed by the content they are computed from instead of by the position of a node, so
//! that they survive any change of their file, Rust structure modifications included.
//!
//! The values cached for a node are dropped when an edit touches the node, or with the whole
//! tree on a Rust structure modification. A value that only depends on the text of its node
//! (and on dependencies that change rarely), like the expansion of a macro call in a function
//! body, can be found again by its content: after an edit elsewhere in the file the same macro
//! call, now at another offset, takes the value over instead of computing it again.
//!
//! A value is *claimed* by one node per revision of its file, so that several nodes with equal
//! contents (e.g. `println!("a")` twice in a function) get values of their own. A value claimed
//! in an earlier revision is handed to the first node with the same content asking for it,
//! which *rebinds* it (see [`Rebind`]). Claims follow their nodes through edits that leave the
//! nodes untouched, see [`PreservedCache::relocate_claims`], so that a relocated value that
//! refers to a preserved value keeps it.

use std::any::{Any, type_name};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use dashmap::DashMap;
use parking_lot::Mutex;
use rover_base::ids::TreeId;
use rover_base::mod_tracker::Revision;
use rover_base::stdext::mark_stack;
use rover_syntax::ptr::NodeKey;
use rustc_hash::{FxBuildHasher, FxHashMap};
use smallvec::SmallVec;

use crate::cache::{CacheKey, CacheNs, Deps, stamp};
use crate::relocate::TreeRelocation;
use crate::revision::DbRevisions;

type AnyValue = Arc<dyn Any + Send + Sync>;

/// How a preserved value changes hands, passed to the `rebind` callback of
/// [`PreservedCache::get_or_compute`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rebind {
    /// The node that claimed the value only moved: the edit of its file left it untouched.
    Moved,
    /// Another node with the same content takes the value over.
    Reclaimed,
}

/// Identifies a preserved value: the namespace, the node that claims the value and the hash of
/// the content the value is computed from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PreservedKey {
    pub ns: CacheNs,
    pub owner: NodeKey,
    pub content: u64,
}

/// The lookups of preserved values of one namespace, see [`PreservedCache::stats`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PreservedStats {
    /// Values found by their content, whether they had to be rebound or not.
    pub hits: u64,
    /// Values computed because no value with the content was available.
    pub misses: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Claim {
    rev: Revision,
    owner: NodeKey,
}

struct Slot {
    value: AnyValue,
    stamp: u64,
    claim: Claim,
    /// How the value must be rebound to its claimant, until it is.
    pending: Option<Rebind>,
    last_access: u64,
}

#[derive(Default)]
struct Partition {
    slots: FxHashMap<(CacheNs, u64), SmallVec<[Slot; 1]>>,
    len: usize,
}

impl Partition {
    fn evict(&mut self, max_entries: usize) {
        let target = max_entries - max_entries / 4;
        let excess = self.len.saturating_sub(target);
        if excess == 0 {
            return;
        }
        let mut accesses: Vec<u64> = self
            .slots
            .values()
            .flatten()
            .map(|slot| slot.last_access)
            .collect();
        accesses.select_nth_unstable(excess - 1);
        let threshold = accesses[excess - 1];
        let mut removed = 0;
        self.slots.retain(|_, slots| {
            slots.retain(|slot| {
                let keep = slot.last_access > threshold || removed >= excess;
                removed += usize::from(!keep);
                keep
            });
            !slots.is_empty()
        });
        self.len -= removed;
    }
}

/// The storage of preserved values: one partition per physical tree, kept until the file is
/// deleted or all caches are dropped.
pub struct PreservedCache {
    trees: DashMap<TreeId, Mutex<Partition>, FxBuildHasher>,
    stats: DashMap<CacheNs, PreservedStats, FxBuildHasher>,
    clock: AtomicU64,
    max_entries_per_tree: AtomicUsize,
}

impl Default for PreservedCache {
    fn default() -> PreservedCache {
        PreservedCache {
            trees: DashMap::default(),
            stats: DashMap::default(),
            clock: AtomicU64::new(0),
            max_entries_per_tree: AtomicUsize::new(PreservedCache::DEFAULT_MAX_ENTRIES_PER_TREE),
        }
    }
}

impl PreservedCache {
    pub const DEFAULT_MAX_ENTRIES_PER_TREE: usize = 8192;

    pub fn new() -> PreservedCache {
        PreservedCache::default()
    }

    pub fn set_max_entries_per_tree(&self, max_entries: usize) {
        self.max_entries_per_tree
            .store(max_entries.max(1), Ordering::Relaxed);
    }

    /// The value with content hash `key.content` claimed by `key.owner`, a node of a physical
    /// tree.
    ///
    /// The value claimed by `owner` in the current revision of its file is returned as is. If
    /// there is none, a value with the same content claimed in an earlier revision is claimed
    /// by `owner` and passed to `rebind`, which adapts it to `owner` (e.g. updates the links
    /// from the value to its node). Otherwise `compute` runs; `Ok` values are kept.
    ///
    /// A value stays valid while the trackers of `deps` stay the same; the tree of `owner` is
    /// not a dependency. Values of nodes of ephemeral trees, which never change, are not kept.
    pub fn get_or_compute<T, E>(
        &self,
        revisions: &DbRevisions,
        key: PreservedKey,
        deps: Deps,
        compute: impl FnOnce() -> Result<T, E>,
        rebind: impl FnOnce(&T, Rebind),
    ) -> Result<T, E>
    where
        T: Clone + Send + Sync + 'static,
    {
        let PreservedKey { ns, owner, content } = key;
        let Some(file_id) = owner.tree_id.file_id() else {
            return compute();
        };
        let rev = revisions.file_content_rev(file_id);
        let claim = Claim { rev, owner };
        let stamp = deps_stamp(revisions, ns, deps);
        let found = self.claim(owner.tree_id, (ns, content), claim, stamp);
        if let Some((value, rebound)) = found
            && let Some(value) = downcast::<T>(ns, &value)
        {
            self.record(ns, |stats| stats.hits += 1);
            if let Some(how) = rebound {
                rebind(&value, how);
                self.mark_bound(owner.tree_id, (ns, content), claim);
            }
            return Ok(value);
        }

        self.record(ns, |stats| stats.misses += 1);
        let stack = mark_stack();
        let value = compute()?;
        if !stack.may_cache_now() {
            return Ok(value);
        }
        let partition = self.trees.entry(owner.tree_id).or_default();
        let mut partition = partition.lock();
        let slots = partition.slots.entry((ns, content)).or_default();
        // Another thread may have computed the value of `owner` in the meantime
        if let Some(slot) = slots.iter().find(|slot| slot.claim == claim)
            && let Some(existing) = downcast::<T>(ns, &slot.value)
        {
            return Ok(existing);
        }
        slots.push(Slot {
            value: Arc::new(value.clone()),
            stamp,
            claim,
            pending: None,
            last_access: self.tick(),
        });
        partition.len += 1;
        let max_entries = self.max_entries_per_tree.load(Ordering::Relaxed);
        if partition.len > max_entries {
            partition.evict(max_entries);
        }
        Ok(value)
    }

    /// Finds the value of `key` claimed by `claim.owner` or claims a free one. Returns the
    /// value and how it must be rebound, if at all.
    fn claim(
        &self,
        tree_id: TreeId,
        key: (CacheNs, u64),
        claim: Claim,
        stamp: u64,
    ) -> Option<(AnyValue, Option<Rebind>)> {
        let partition = self.trees.get(&tree_id)?;
        let mut partition = partition.lock();
        let slots = partition.slots.get_mut(&key)?;
        let before = slots.len();
        slots.retain(|slot| slot.stamp == stamp);
        let removed = before - slots.len();
        let found = slots
            .iter()
            .position(|slot| slot.claim == claim)
            .or_else(|| {
                let index = slots.iter().position(|slot| slot.claim.rev != claim.rev)?;
                slots[index].claim = claim;
                slots[index].pending = Some(Rebind::Reclaimed);
                Some(index)
            });
        let result = found.map(|index| {
            let slot = &mut slots[index];
            slot.last_access = self.tick();
            (slot.value.clone(), slot.pending)
        });
        if slots.is_empty() {
            partition.slots.remove(&key);
        }
        partition.len -= removed;
        result
    }

    /// Records that the value of `key` claimed with `claim` is bound to its claimant. Until
    /// then, every request of the claimant rebinds the value.
    fn mark_bound(&self, tree_id: TreeId, key: (CacheNs, u64), claim: Claim) {
        let Some(partition) = self.trees.get(&tree_id) else {
            return;
        };
        let mut partition = partition.lock();
        if let Some(slot) = partition
            .slots
            .get_mut(&key)
            .and_then(|slots| slots.iter_mut().find(|slot| slot.claim == claim))
        {
            slot.pending = None;
        }
    }

    /// Moves the claims of the values of the tree of `relocation` made in revision `old_rev`
    /// to the nodes the claimants became in revision `new_rev`, if the change left them
    /// untouched. Other claims are left to lapse, so their values go to the first node with
    /// the same content asking for them.
    pub fn relocate_claims(
        &self,
        relocation: &TreeRelocation,
        old_rev: Revision,
        new_rev: Revision,
    ) {
        let Some(partition) = self.trees.get(&relocation.tree_id()) else {
            return;
        };
        let mut partition = partition.lock();
        for slot in partition.slots.values_mut().flatten() {
            if slot.claim.rev != old_rev {
                continue;
            }
            if let Some(owner) = relocation.relocate_owner(slot.claim.owner) {
                slot.claim = Claim {
                    rev: new_rev,
                    owner,
                };
                slot.pending.get_or_insert(Rebind::Moved);
            }
        }
    }

    /// Drops the values of a deleted file.
    pub fn drop_tree(&self, tree_id: TreeId) {
        self.trees.remove(&tree_id);
    }

    pub fn clear(&self) {
        self.trees.clear();
    }

    pub fn tree_entry_count(&self, tree_id: TreeId) -> usize {
        self.trees
            .get(&tree_id)
            .map_or(0, |partition| partition.lock().len)
    }

    /// The lookups of the values of `ns` since the database was created.
    pub fn stats(&self, ns: CacheNs) -> PreservedStats {
        self.stats.get(&ns).map(|it| *it).unwrap_or_default()
    }

    fn record(&self, ns: CacheNs, f: impl FnOnce(&mut PreservedStats)) {
        f(&mut self.stats.entry(ns).or_default());
    }

    fn tick(&self) -> u64 {
        self.clock.fetch_add(1, Ordering::Relaxed)
    }
}

fn deps_stamp(revisions: &DbRevisions, ns: CacheNs, deps: Deps) -> u64 {
    stamp(
        revisions,
        &CacheKey::project(ns),
        Deps::from_flags(deps.flags),
    )
}

fn downcast<T: Clone + 'static>(ns: CacheNs, value: &AnyValue) -> Option<T> {
    let value = value.downcast_ref::<T>();
    if value.is_none() {
        tracing::error!("preserved value {ns:?} is read as {}", type_name::<T>());
    }
    value.cloned()
}

impl std::fmt::Debug for PreservedCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreservedCache")
            .field("trees", &self.trees.len())
            .finish()
    }
}
