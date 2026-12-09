//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsEnumItem.kt

use rover_base::icons::{RsIcon, RsIcons};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsEnumItem, RsEnumVariant};

use crate::psi::element::PsiNode;
use crate::psi::ext::{
    RsDocAndAttributeOwnerExt, RsMetaItemRsMetaItemPsiOrStubExt, RsVisibilityRsVisibilityOwnerExt,
};
use crate::resolve::KnownItemsRsElementExt;
use crate::stubs::stub_implementations::RsStubNode;
use crate::types::ty::TyInteger;

pub trait RsEnumItemExt {
    /// Whether the enum is `Option` or `Result` of the standard library.
    fn is_std_option_or_result(&self, db: &RoverDb) -> bool;

    fn variants(&self, db: &RoverDb) -> Vec<PsiNode<RsEnumVariant>>;

    /// The type of the discriminant: the last integer type of the `#[repr]` attributes,
    /// `isize` by default.
    fn repr_type(&self, db: &RoverDb) -> TyInteger;

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon;
}

impl RsEnumItemExt for PsiNode<RsEnumItem> {
    fn is_std_option_or_result(&self, db: &RoverDb) -> bool {
        let known_items = self.known_items(db);
        let key = self.node_key();
        [known_items.option(db), known_items.result(db)]
            .into_iter()
            .flatten()
            .any(|item| item.node_key() == key)
    }

    fn variants(&self, db: &RoverDb) -> Vec<PsiNode<RsEnumVariant>> {
        self.enum_body(db)
            .map(|body| body.enum_variant_list(db))
            .unwrap_or_default()
    }

    fn repr_type(&self, db: &RoverDb) -> TyInteger {
        self.query_attributes(db)
            .repr_attributes(db)
            .into_iter()
            .flat_map(|attr| {
                attr.meta_item_args(db)
                    .map(|args| args.meta_item_list(db))
                    .unwrap_or_default()
            })
            .filter_map(|item| TyInteger::from_name(item.name(db)?.as_str()))
            .last()
            .unwrap_or(TyInteger::ISize)
    }

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon {
        self.icon_with_visibility(db, flags, RsIcons::ENUM)
    }
}

pub trait RsEnumItemRsStubNodeExt<'a> {
    /// The variant stubs of an enum stub.
    fn variants(&self) -> Vec<RsStubNode<'a>>;
}

impl<'a> RsEnumItemRsStubNodeExt<'a> for RsStubNode<'a> {
    fn variants(&self) -> Vec<RsStubNode<'a>> {
        self.enum_body()
            .map(|body| body.children_of_kind(SyntaxKind::ENUM_VARIANT).collect())
            .unwrap_or_default()
    }
}
