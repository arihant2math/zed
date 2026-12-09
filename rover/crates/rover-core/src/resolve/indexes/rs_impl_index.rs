//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/indexes/RsImplIndex.kt

use rover_db::RoverDb;

use crate::resolve::rs_cached_impl_item::RsCachedImplItem;
use crate::types::ty_fingerprint::TyFingerprint;

/// Impls by the fingerprint of their self type, indexed by
/// [`RS_IMPL_INDEX`](crate::stubs::stub_indexing::RS_IMPL_INDEX).
pub struct RsImplIndex;

impl RsImplIndex {
    /// Note this method may return false positives
    /// @see TyFingerprint
    pub fn find_potential_impls(db: &RoverDb, tyf: &TyFingerprint) -> Vec<RsCachedImplItem> {
        todo!()
    }
}
