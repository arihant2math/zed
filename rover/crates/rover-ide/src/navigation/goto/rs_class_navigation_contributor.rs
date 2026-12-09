//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/navigation/goto/RsClassNavigationContributor.kt

use rover_core::psi::element::RsNode;
use rover_core::stubs::index::RsGotoClassIndex;
use rover_db::index::StubIndex;
use smol_str::SmolStr;

use crate::navigation::goto::rs_navigation_contributor_base::RsNavigationContributorBase;

/// "Go to class": structs, enums, traits and type aliases by name.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsClassNavigationContributor;

impl RsNavigationContributorBase for RsClassNavigationContributor {
    fn index_key(&self) -> StubIndex<SmolStr, RsNode> {
        RsGotoClassIndex::KEY
    }
}
