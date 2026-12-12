//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsAttr.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsInnerAttr, RsMetaItem, RsOuterAttr};

use rover_syntax::generated::SyntaxKind;

use crate::psi::element::{FromPsiNode, PsiNode, RsElement};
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
        let parent = self.parent(db)?;
        match self.kind() {
            SyntaxKind::OUTER_ATTR => AnyRsDocAndAttributeOwner::from_psi_node(parent),
            SyntaxKind::INNER_ATTR => match parent.kind() {
                SyntaxKind::MEMBERS | SyntaxKind::MATCH_BODY => {
                    AnyRsDocAndAttributeOwner::from_psi_node(parent.parent(db)?)
                }
                SyntaxKind::BLOCK => match parent.parent(db) {
                    Some(grand_parent) if grand_parent.kind() == SyntaxKind::FUNCTION => {
                        AnyRsDocAndAttributeOwner::from_psi_node(grand_parent)
                    }
                    _ => AnyRsDocAndAttributeOwner::from_psi_node(parent),
                },
                _ => AnyRsDocAndAttributeOwner::from_psi_node(parent),
            },
            kind => {
                tracing::error!("Unsupported attribute type: {kind:?}");
                None
            }
        }
    }
}
