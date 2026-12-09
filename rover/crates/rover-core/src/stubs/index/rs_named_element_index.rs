//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/stubs/index/RsNamedElementIndex.kt

use rover_db::RoverDb;
use rover_db::index::{GlobalSearchScope, StubIndex};
use smol_str::SmolStr;

use crate::psi::element::{AnyRsNamedElement, FromPsiNode, RsNode};
use crate::stubs::index::get_elements;
use crate::stubs::stub_indexing::RS_NAMED_ELEMENT_INDEX;

/// Named elements by name.
pub struct RsNamedElementIndex;

impl RsNamedElementIndex {
    pub const KEY: StubIndex<SmolStr, RsNode> = RS_NAMED_ELEMENT_INDEX;

    pub fn find_elements_by_name(
        db: &RoverDb,
        target: &str,
        scope: &GlobalSearchScope,
    ) -> Vec<AnyRsNamedElement> {
        get_elements(db, &Self::KEY, &SmolStr::new(target), scope)
            .into_iter()
            .filter_map(AnyRsNamedElement::from_psi_node)
            .collect()
    }
}
