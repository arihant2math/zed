//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/indexes/RsLangItemIndex.kt

use rover_base::stdext::CollectionsVecExt;
use rover_db::RoverDb;
use rover_db::index::GlobalSearchScope;
use smol_str::SmolStr;

use crate::psi::element::{AnyRsNamedElement, FromPsiNode};
use crate::psi::ext::{CfgUtilsExt, RsElementExt};
use crate::stubs::index::get_elements;
use crate::stubs::stub_indexing::RS_LANG_ITEM_INDEX;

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
        get_elements(
            db,
            &RS_LANG_ITEM_INDEX,
            &SmolStr::new(lang_attribute),
            &GlobalSearchScope::All,
        )
        .into_iter()
        .filter_map(AnyRsNamedElement::from_psi_node)
        .collect::<Vec<_>>()
        .single_or_filter(|it| it.containing_crate(db).norm_name() == crate_name)
        .single_or_filter(|it| it.exists_after_expansion(db))
        .into_iter()
        .next()
    }
}
