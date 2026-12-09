//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/infer/ProjectionCache.kt

use crate::types::infer::type_inference::TyWithObligations;
use crate::types::ty::{Ty, TyProjection};
use crate::utils::snapshot::{Snapshot, SnapshotMap, Snapshotable};

/// The projection cache. Unlike the standard caches, this can include infcx-dependent type
/// variables - therefore, we have to roll the cache back each time we roll a snapshot back, to
/// avoid assumptions on yet-unresolved inference variables.
///
/// Because of that, projection cache entries can be "stranded" and left inaccessible when type
/// variables inside the key are resolved. We make no attempt to recover or remove "stranded"
/// entries, but rather let them be (for the lifetime of the
/// [`RsInferenceContext`](crate::types::infer::RsInferenceContext)).
#[derive(Default)]
pub struct ProjectionCache {
    map: SnapshotMap<TyProjection, ProjectionCacheEntry>,
}

impl ProjectionCache {
    pub fn new() -> ProjectionCache {
        ProjectionCache::default()
    }

    pub fn start_snapshot(&self) -> Box<dyn Snapshot> {
        self.map.start_snapshot()
    }

    /// Try to start normalize `key`. If we hits the cache (normalization already occurred), the
    /// function just returns the value from the cache. Otherwise it puts
    /// [`ProjectionCacheEntry::InProgress`] value to the cache and returns `None`.
    pub fn try_start(&self, key: &TyProjection) -> Option<ProjectionCacheEntry> {
        let entry = self.map.get(key);
        if entry.is_none() {
            self.map.put(key.clone(), ProjectionCacheEntry::InProgress);
        }
        entry
    }

    fn put(&self, key: &TyProjection, value: ProjectionCacheEntry) {
        if self.map.put(key.clone(), value).is_none() {
            tracing::error!("never started projecting for `{key:?}`");
        }
    }

    pub fn put_ty(&self, key: &TyProjection, value: TyWithObligations<Ty>) {
        self.put(key, ProjectionCacheEntry::NormalizedTy(value));
    }

    pub fn ambiguous(&self, key: &TyProjection) {
        self.put(key, ProjectionCacheEntry::Ambiguous);
    }

    pub fn error(&self, key: &TyProjection) {
        self.put(key, ProjectionCacheEntry::Error);
    }
}

#[derive(Debug, Clone)]
pub enum ProjectionCacheEntry {
    InProgress,
    Ambiguous,
    Error,
    NormalizedTy(TyWithObligations<Ty>),
}
