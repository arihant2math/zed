//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsImplItem.kt

use std::iter;
use std::sync::Arc;

use rover_base::icons::{RsIcon, RsIcons};
use rover_db::RoverDb;
use rover_db::cache::{CacheKey, CacheNs};
use rover_syntax::ast_traits::support;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsImplItem, RsMembers, RsTraitItem, RsTypeAlias};
use rover_syntax::red::SyntaxToken;

use crate::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode};
use crate::psi::ext::{
    PsiElementPsiNodeExt, RsDocAndAttributeOwnerExt, RsElementExt, RsMembersAbstractablesExt,
    RsNamedElement, RsTraitItemBoundElementExt, RsTraitOrImpl, RsTraitOrImplExt, RsTraitRefExt,
    RsUnsafetyOwner, StubbedAttributeProperty,
};
use crate::psi::rs_psi_manager::rust_structure_or_any_psi_modification_tracker;
use crate::resolve::{KnownItemsRsElementExt, RsCachedImplItem};
use crate::stubs::stub_implementations::RsImplItemStub;
use crate::types::BoundElement;
use crate::types::extensions::ExtensionsRsTypeReferenceExt;
use crate::types::ty::{Ty, TyAdt, TyKind};

impl RsUnsafetyOwner for PsiNode<RsImplItem> {
    fn unsafe_(&self, db: &RoverDb) -> Option<SyntaxToken> {
        self.syntax_node(db).unsafe_()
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
        let bound = self.trait_ref(db)?.resolve_to_bound_trait(db)?;
        Some(BoundElement::with_subst(bound.element, bound.subst))
    }

    /// The associated types of the impl and the associated types of the implemented trait it
    /// does not define. Cached until the Rust structure or any PSI changes.
    fn associated_types_transitively(&self, db: &RoverDb) -> Vec<PsiNode<RsTypeAlias>> {
        let key = CacheKey::new(ASSOCIATED_TYPES_TRANSITIVELY_KEY, self.node_key());
        let deps = rust_structure_or_any_psi_modification_tracker(db, self);
        db.cached(key, deps, || do_get_associated_types_transitively(db, self))
    }
}

const ASSOCIATED_TYPES_TRANSITIVELY_KEY: CacheNs =
    CacheNs::new("ASSOCIATED_TYPES_TRANSITIVELY_KEY");
const CACHED_IMPL_ITEM_KEY: CacheNs = CacheNs::new("CACHED_IMPL_ITEM_KEY");

fn do_get_associated_types_transitively(
    db: &RoverDb,
    impl_: &PsiNode<RsImplItem>,
) -> Vec<PsiNode<RsTypeAlias>> {
    // `#[cfg(feature = "std")] type Ok = ..; #[cfg(not(feature = "std"))] type Ok = ..;`
    let impl_aliases: Vec<_> = impl_
        .expanded_members(db)
        .types()
        .into_iter()
        .filter(|alias| alias.is_enabled_by_cfg_self(db, None))
        .collect();
    let trait_aliases = impl_
        .implemented_trait(db)
        .map(|it| it.associated_types_transitively(db))
        .unwrap_or_default();
    let missing = trait_aliases
        .into_iter()
        .filter(|trait_alias| {
            let name = trait_alias.name(db);
            !impl_aliases.iter().any(|it| it.name(db) == name)
        })
        .collect::<Vec<_>>();
    impl_aliases.into_iter().chain(missing).collect()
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
        support::token(&self.syntax(db), SyntaxKind::DEFAULT.raw())
    }

    fn is_negative_impl(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_negative_impl(),
            None => self.syntax_node(db).excl().is_some(),
        }
    }

    fn is_reservation_impl(&self, db: &RoverDb) -> bool {
        IMPL_ITEM_IS_RESERVATION_IMPL_PROP.get_by_psi(db, self)
    }

    fn implementing_type(&self, db: &RoverDb) -> Option<TyAdt> {
        match self.type_reference(db)?.norm_type(db).kind() {
            TyKind::Adt(adt) => Some(adt.clone()),
            _ => None,
        }
    }

    fn cached_impl_item(&self, db: &RoverDb) -> Arc<RsCachedImplItem> {
        let key = CacheKey::new(CACHED_IMPL_ITEM_KEY, self.node_key());
        // The dependencies only matter for a new value, and computing them takes longer than
        // finding the cached one
        if let Some(cached) = db.caches().get(db.revisions(), &key) {
            return cached;
        }
        let containing_crate = self.containing_crate(db);
        let (_, deps) = RsCachedImplItem::to_cached_result(db, self, Some(&containing_crate), ());
        db.cached(key, deps, || {
            Arc::new(RsCachedImplItem::new(db, self.clone()))
        })
    }

    fn icon(&self, _db: &RoverDb, _flags: u32) -> RsIcon {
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
    let Some(trait_ref) = impl_.trait_ref(db) else {
        return true;
    };
    let Some(bound_trait) = trait_ref.resolve_to_bound_trait(db) else {
        return true;
    };
    if is_same_crate(&to_element(&bound_trait.element)) {
        return true;
    }
    let Some(self_ty) = impl_.type_reference(db).map(|it| it.norm_type(db)) else {
        return true;
    };
    let type_parameters = bound_trait
        .subst
        .types()
        .cloned()
        .chain(iter::once(self_ty));
    type_parameters.into_iter().any(|ty_wrapped| {
        let ty = unwrap_fundamental_types(db, &ty_wrapped);
        match ty.kind() {
            TyKind::Unknown => return true,
            // `impl ForeignTrait<LocalStruct> for ForeignStruct`
            TyKind::Adt(adt) if is_same_crate(&to_element(&adt.item)) => return true,
            // `impl ForeignTrait for Box<dyn LocalTrait>`
            TyKind::TraitObject(object)
                if object
                    .base_trait(db)
                    .is_none_or(|it| is_same_crate(&to_element(&it))) =>
            {
                return true;
            }
            _ => {}
        }
        // `impl<T> ForeignTrait for Box<T>` in stdlib
        matches!(ty_wrapped.kind(), TyKind::Adt(adt) if is_same_crate(&to_element(&adt.item)))
    })
}

fn to_element(it: &impl PsiElement) -> AnyRsElement {
    AnyRsElement::from_psi_node(it.psi())
        .expect("invariant: every Rust PSI element is an AnyRsElement")
}

/// The type behind a fundamental type constructor: `T` for `&T`, `&mut T`, `Box<T>` and
/// `Pin<T>`.
fn unwrap_fundamental_types(db: &RoverDb, ty: &Ty) -> Ty {
    match ty.kind() {
        TyKind::Reference(reference) => reference.referenced.clone(),
        TyKind::Adt(adt) => {
            let known_items = adt.item.known_items(db);
            let is_box = known_items.box_(db).as_ref() == Some(&adt.item);
            let is_pin = known_items.pin(db).as_ref() == Some(&adt.item);
            if is_box || is_pin {
                return adt
                    .type_arguments
                    .first()
                    .cloned()
                    .unwrap_or_else(|| ty.clone());
            }
            ty.clone()
        }
        _ => ty.clone(),
    }
}
