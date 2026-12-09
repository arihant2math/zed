//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsReferenceCached.kt

use rover_db::RoverDb;

use crate::psi::element::AnyRsElement;
use crate::resolve::ref_::rs_reference::RsReference;
use crate::resolve::ref_::rs_resolve_cache::{ResolveCacheDependency, RsResolveCache};

/// A reference whose resolve results are memoized in [`RsResolveCache`]. Implementors compute
/// the results in [`RsReferenceCached::resolve_inner`] and implement
/// [`RsReference::multi_resolve`] as [`RsReferenceCached::cached_multi_resolve`].
pub trait RsReferenceCached: RsReference {
    fn resolve_inner(&self, db: &RoverDb) -> Vec<AnyRsElement>;

    fn cache_dependency(&self) -> ResolveCacheDependency {
        ResolveCacheDependency::LocalAndRustStructure
    }

    fn cached_multi_resolve(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        RsResolveCache::get_instance(db)
            .resolve_with_caching(db, &self.element(), self.cache_dependency(), |_| {
                self.resolve_inner(db)
            })
            .unwrap_or_default()
    }
}
