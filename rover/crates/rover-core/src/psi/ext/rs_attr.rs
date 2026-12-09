//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsAttr.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsInnerAttr, RsMetaItem, RsOuterAttr};

use crate::psi::element::{PsiNode, RsElement};
use crate::psi::ext::AnyRsDocAndAttributeOwner;

/// An inner or outer attribute.
pub trait RsAttr: RsElement {
    fn meta_item(&self, db: &RoverDb) -> Option<PsiNode<RsMetaItem>>;
}

any_rs_enum! {
    $ dispatch_attr;
    /// An IntelliJ-Rust `RsAttr`.
    AnyRsAttr {
        InnerAttr(RsInnerAttr) = INNER_ATTR,
        OuterAttr(RsOuterAttr) = OUTER_ATTR,
    }
}

impl RsAttr for PsiNode<RsInnerAttr> {
    fn meta_item(&self, db: &RoverDb) -> Option<PsiNode<RsMetaItem>> {
        PsiNode::<RsInnerAttr>::meta_item(self, db)
    }
}

impl RsAttr for PsiNode<RsOuterAttr> {
    fn meta_item(&self, db: &RoverDb) -> Option<PsiNode<RsMetaItem>> {
        PsiNode::<RsOuterAttr>::meta_item(self, db)
    }
}

impl RsAttr for AnyRsAttr {
    fn meta_item(&self, db: &RoverDb) -> Option<PsiNode<RsMetaItem>> {
        dispatch_attr!(self, |it| RsAttr::meta_item(it, db))
    }
}

pub trait RsAttrExt: RsAttr {
    /// The element the attribute is attached to: the parent of an outer attribute, the item
    /// an inner attribute is inside of.
    fn owner(&self, db: &RoverDb) -> Option<AnyRsDocAndAttributeOwner>;
}

impl<T: RsAttr + ?Sized> RsAttrExt for T {
    fn owner(&self, db: &RoverDb) -> Option<AnyRsDocAndAttributeOwner> {
        todo!()
    }
}
