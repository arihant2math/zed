//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsItemElement.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsConstant, RsEnumItem, RsExternCrateItem, RsForeignModItem, RsFunction, RsImplItem, RsMacro2,
    RsModDeclItem, RsModItem, RsStructItem, RsTraitAlias, RsTraitItem, RsTypeAlias, RsUseItem,
};
use rover_syntax::red::SyntaxToken;

pub use crate::psi::element::AnyRsItemElement;
use crate::psi::element::{PsiNode, RsElement};
use crate::psi::ext::{RsDocAndAttributeOwner, RsOuterAttributeOwner, RsVisibilityOwner};

/// An item: an element of `RS_ITEMS`.
pub trait RsItemElement: RsVisibilityOwner + RsOuterAttributeOwner {}

macro_rules! item_elements {
    ($($node:ty),+ $(,)?) => {
        $(impl RsItemElement for PsiNode<$node> {})+
    };
}

item_elements!(
    RsConstant,
    RsEnumItem,
    RsExternCrateItem,
    RsForeignModItem,
    RsFunction,
    RsImplItem,
    RsMacro2,
    RsModDeclItem,
    RsModItem,
    RsStructItem,
    RsTraitAlias,
    RsTraitItem,
    RsTypeAlias,
    RsUseItem,
);

impl RsDocAndAttributeOwner for AnyRsItemElement {}

impl RsOuterAttributeOwner for AnyRsItemElement {}

impl RsItemElement for AnyRsItemElement {}

pub trait RsItemElementExt: RsItemElement {
    /// The kind of the item as it is called in diagnostics, like `function` or `trait alias`.
    fn item_kind_name(&self, db: &RoverDb) -> &'static str;

    /// The indefinite article for [`RsItemElementExt::item_kind_name`].
    fn article(&self) -> &'static str;

    /// The keyword that starts the definition of the item, like `fn` or `struct`.
    fn item_def_keyword(&self, db: &RoverDb) -> Option<SyntaxToken>;
}

impl<T: RsItemElement + ?Sized> RsItemElementExt for T {
    fn item_kind_name(&self, db: &RoverDb) -> &'static str {
        todo!()
    }

    fn article(&self) -> &'static str {
        if self.kind() == rover_syntax::generated::SyntaxKind::IMPL_ITEM {
            "an"
        } else {
            "a"
        }
    }

    fn item_def_keyword(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }
}

/// The items that are visible from `scope` in the types namespace.
pub fn filter_in_scope<T: RsItemElement + Clone>(
    db: &RoverDb,
    items: impl IntoIterator<Item = T>,
    scope: &impl RsElement,
) -> Vec<T> {
    todo!()
}
