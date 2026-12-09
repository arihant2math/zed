//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/indexes/RsAliasIndex.kt

use rover_db::RoverDb;
use smol_str::SmolStr;

use crate::types::ty_fingerprint::TyFingerprint;

/// Names of type aliases and `use` aliases by the fingerprint of the type they alias, indexed by
/// [`RS_ALIAS_INDEX`](crate::stubs::stub_indexing::RS_ALIAS_INDEX).
pub struct RsAliasIndex;

impl RsAliasIndex {
    pub fn find_potential_aliases(db: &RoverDb, tyf: &TyFingerprint) -> Vec<SmolStr> {
        todo!()
    }
}
