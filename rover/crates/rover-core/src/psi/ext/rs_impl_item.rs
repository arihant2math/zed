//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsImplItem.kt

use std::sync::Arc;

use rover_base::icons::{RsIcon, RsIcons};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsImplItem, RsMembers, RsTraitItem, RsTypeAlias};
use rover_syntax::red::SyntaxToken;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::ext::{RsTraitOrImpl, RsUnsafetyOwner, StubbedAttributeProperty};
use crate::resolve::RsCachedImplItem;
use crate::stubs::stub_implementations::RsImplItemStub;
use crate::types::BoundElement;
use crate::types::ty::{Ty, TyAdt};

impl RsUnsafetyOwner for PsiNode<RsImplItem> {
    fn unsafe_(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }

    fn is_unsafe(&self, db: &RoverDb) -> bool {
        self.unsafe_(db).is_some()
    }
}

impl RsTraitOrImpl for PsiNode<RsImplItem> {
    fn members(&self, db: &RoverDb) -> Option<PsiNode<RsMembers>> {
        PsiNode::<RsImplItem>::members(self, db)
    }

    /// The implemented trait with the generic arguments of the trait reference.
    fn implemented_trait(&self, db: &RoverDb) -> Option<BoundElement<PsiNode<RsTraitItem>>> {
        todo!()
    }

    /// The associated types of the impl and the associated types of the implemented trait it
    /// does not define. Cached until the Rust structure or any PSI changes.
    fn associated_types_transitively(&self, db: &RoverDb) -> Vec<PsiNode<RsTypeAlias>> {
        todo!()
    }
}

pub trait RsImplItemExt {
    /// The `default` keyword.
    fn default(&self, db: &RoverDb) -> Option<SyntaxToken>;

    /// Whether the impl is negative: `impl !Sync for Bar`.
    fn is_negative_impl(&self, db: &RoverDb) -> bool;

    /// Whether the impl has `#[rustc_reservation_impl]`.
    fn is_reservation_impl(&self, db: &RoverDb) -> bool;

    /// The ADT the impl is for.
    fn implementing_type(&self, db: &RoverDb) -> Option<TyAdt>;

    /// The cached data of the impl used by trait selection.
    fn cached_impl_item(&self, db: &RoverDb) -> Arc<RsCachedImplItem>;

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon;
}

impl RsImplItemExt for PsiNode<RsImplItem> {
    fn default(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }

    fn is_negative_impl(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_reservation_impl(&self, db: &RoverDb) -> bool {
        IMPL_ITEM_IS_RESERVATION_IMPL_PROP.get_by_psi(db, self)
    }

    fn implementing_type(&self, db: &RoverDb) -> Option<TyAdt> {
        todo!()
    }

    fn cached_impl_item(&self, db: &RoverDb) -> Arc<RsCachedImplItem> {
        todo!()
    }

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon {
        RsIcons::IMPL
    }
}

pub static IMPL_ITEM_IS_RESERVATION_IMPL_PROP: StubbedAttributeProperty<RsImplItem> =
    StubbedAttributeProperty::new(
        |db, attrs| attrs.has_attribute(db, "rustc_reservation_impl"),
        |db, attrs| attrs.has_attribute(db, "rustc_reservation_impl"),
        RsImplItemStub::may_be_reservation_impl,
    );

/// Whether the impl satisfies the orphan rules: the trait or one of the types is local
/// according to `is_same_crate`.
pub fn check_orphan_rules(
    db: &RoverDb,
    impl_: &PsiNode<RsImplItem>,
    is_same_crate: &dyn Fn(&AnyRsElement) -> bool,
) -> bool {
    todo!()
}

/// The type behind a fundamental type constructor: `T` for `&T`, `&mut T`, `Box<T>` and
/// `Pin<T>`.
fn unwrap_fundamental_types(db: &RoverDb, ty: &Ty) -> Ty {
    todo!()
}
