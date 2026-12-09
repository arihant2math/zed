//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractSubsetUtils.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{RsMetaItemRsMetaItemPsiOrStubExt, RsOuterAttributeOwner};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsOuterAttr;

/// The outer attributes of `enum_` named by one of `supported_attributes`, which carry over to
/// an item extracted from it.
pub fn find_transitive_attributes(
    db: &RoverDb,
    enum_: &impl RsOuterAttributeOwner,
    supported_attributes: &[&str],
) -> Vec<PsiNode<RsOuterAttr>> {
    enum_
        .outer_attr_list(db)
        .into_iter()
        .filter(|attr| {
            attr.meta_item(db)
                .and_then(|meta_item| meta_item.name(db))
                .is_some_and(|name| supported_attributes.contains(&name.as_str()))
        })
        .collect()
}
