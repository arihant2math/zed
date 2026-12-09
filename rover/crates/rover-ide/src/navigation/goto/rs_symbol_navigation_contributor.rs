//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/navigation/goto/RsSymbolNavigationContributor.kt

use rover_core::psi::element::RsNode;
use rover_core::stubs::index::RsNamedElementIndex;
use rover_db::index::StubIndex;
use smol_str::SmolStr;

use crate::navigation::goto::rs_navigation_contributor_base::RsNavigationContributorBase;

/// "Go to symbol": all named elements by name.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsSymbolNavigationContributor;

impl RsNavigationContributorBase for RsSymbolNavigationContributor {
    fn index_key(&self) -> StubIndex<SmolStr, RsNode> {
        RsNamedElementIndex::KEY
    }
}
