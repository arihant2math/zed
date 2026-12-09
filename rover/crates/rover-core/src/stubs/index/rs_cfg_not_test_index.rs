//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/stubs/index/RsCfgNotTestIndex.kt

use rover_cargo::project::workspace::Package;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMetaItem;

use crate::psi::element::PsiNode;

/// An index for `test` cfg options in any negative context like `#[cfg(not(test))]` or
/// `#[cfg(not(and(or(test, ...), ...)))]`.
pub struct RsCfgNotTestIndex;

impl RsCfgNotTestIndex {
    /// Whether the package contains `#[cfg(not(test))]`.
    pub fn has_cfg_not_test(db: &RoverDb, pkg: &Package) -> bool {
        todo!()
    }

    pub fn is_cfg_not_test(db: &RoverDb, psi: &PsiNode<RsMetaItem>) -> bool {
        todo!()
    }
}
