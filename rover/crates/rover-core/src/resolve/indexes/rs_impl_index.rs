//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/indexes/RsImplIndex.kt

use std::sync::Arc;

use rover_db::RoverDb;
use smol_str::SmolStr;

use crate::resolve::rs_cached_impl_item::RsCachedImplItem;
use crate::resolve::scope::RsWithMacrosProjectScope;
use crate::stubs::index::get_elements;
use crate::stubs::stub_indexing::RS_IMPL_INDEX;
use crate::types::ty_fingerprint::TyFingerprint;

/// Impls by the fingerprint of their self type, indexed by
/// [`RS_IMPL_INDEX`](crate::stubs::stub_indexing::RS_IMPL_INDEX).
pub struct RsImplIndex;

impl RsImplIndex {
    /// Note this method may return false positives
    /// @see TyFingerprint
    pub fn find_potential_impls(db: &RoverDb, tyf: &TyFingerprint) -> Vec<Arc<RsCachedImplItem>> {
        let scope = RsWithMacrosProjectScope::new().into();
        get_elements(db, &RS_IMPL_INDEX, &SmolStr::new(&tyf.name), &scope)
            .iter()
            .map(|impl_| RsCachedImplItem::for_impl(db, impl_))
            .collect()
    }
}
