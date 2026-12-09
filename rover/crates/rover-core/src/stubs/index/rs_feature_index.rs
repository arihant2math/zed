//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/stubs/index/RsFeatureIndex.kt

use rover_db::RoverDb;
use rover_db::index::GlobalSearchScope;
use rover_syntax::generated::nodes::RsInnerAttr;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::stubs::index::get_elements;
use crate::stubs::stub_indexing::RS_FEATURE_INDEX;

/// `#![feature(...)]` attributes by feature name, including those under `cfg_attr`.
pub struct RsFeatureIndex;

impl RsFeatureIndex {
    /// The [`RsInnerAttr`]s containing a `feature` attribute with the desired `feature_name`,
    /// including `feature` attributes under `cfg_attr`. Note that it doesn't evaluate `cfg_attr`.
    pub fn get_feature_attributes(db: &RoverDb, feature_name: &str) -> Vec<PsiNode<RsInnerAttr>> {
        get_elements(
            db,
            &RS_FEATURE_INDEX,
            &SmolStr::new(feature_name),
            &GlobalSearchScope::All,
        )
    }
}
