//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveAttrFix.kt

use rover_core::psi::element::PsiElement;
use rover_core::psi::ext::{AnyRsAttr, RsAttr, RsMetaItemRsMetaItemPsiOrStubExt};
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::fixes::remove_element_fix::RemoveElementFix;
use crate::fixes::rs_quick_fix_base::delegate_rs_quick_fix;

/// Removes an attribute.
#[derive(Debug, Clone)]
pub struct RemoveAttrFix(RemoveElementFix);

impl RemoveAttrFix {
    /// The fix named "attribute `name`" after the name of the attribute.
    pub fn new(db: &RoverDb, attr: &AnyRsAttr) -> RemoveAttrFix {
        let name = attr
            .meta_item(db)
            .and_then(|meta_item| meta_item.name(db))
            .map_or_else(String::new, |name| format!(" `{name}`"));
        RemoveAttrFix(RemoveElementFix::new(
            SyntaxElement::Node(attr.syntax(db)),
            format!("attribute{name}"),
        ))
    }
}

delegate_rs_quick_fix!(RemoveAttrFix => 0: RemoveElementFix);
