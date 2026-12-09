//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/indexes/RsLangItemIndex.kt

use rover_db::RoverDb;

use crate::psi::element::AnyRsNamedElement;

/// Items by their `#[lang = "..."]` attribute values, indexed by
/// [`RS_LANG_ITEM_INDEX`](crate::stubs::stub_indexing::RS_LANG_ITEM_INDEX).
pub struct RsLangItemIndex;

impl RsLangItemIndex {
    /// `crate_name` defaults to `AutoInjectedCrates::CORE`.
    pub fn find_lang_item(
        db: &RoverDb,
        lang_attribute: &str,
        crate_name: &str,
    ) -> Option<AnyRsNamedElement> {
        todo!()
    }
}
