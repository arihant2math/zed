//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTraitItem.kt

use rover_base::icons::RsIcon;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsImplItem, RsMembers, RsTraitItem, RsTypeAlias};
use rover_syntax::red::SyntaxToken;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{AnyRsAbstractable, RsTraitOrImpl, RsUnsafetyOwner};
use crate::types::BoundElement;
use crate::types::ty::Ty;

impl RsUnsafetyOwner for PsiNode<RsTraitItem> {
    fn unsafe_(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }

    fn is_unsafe(&self, db: &RoverDb) -> bool {
        todo!()
    }
}

impl RsTraitOrImpl for PsiNode<RsTraitItem> {
    fn members(&self, db: &RoverDb) -> Option<PsiNode<RsMembers>> {
        PsiNode::<RsTraitItem>::members(self, db)
    }

    /// The trait itself with no generic arguments.
    fn implemented_trait(&self, db: &RoverDb) -> Option<BoundElement<PsiNode<RsTraitItem>>> {
        Some(BoundElement::new(self.clone()))
    }

    fn associated_types_transitively(&self, db: &RoverDb) -> Vec<PsiNode<RsTypeAlias>> {
        BoundElement::new(self.clone()).associated_types_transitively(db)
    }
}

pub trait RsTraitItemExt {
    /// The value of `#[lang = "..."]`.
    fn lang_attribute(&self, db: &RoverDb) -> Option<String>;

    /// Whether the trait is the `Sized` lang item.
    fn is_sized_trait(&self, db: &RoverDb) -> bool {
        self.lang_attribute(db).as_deref() == Some("sized")
    }

    /// Whether the trait is an `auto trait`.
    fn is_auto(&self, db: &RoverDb) -> bool;

    /// Whether the trait is a known derivable trait of the standard library whose derive is
    /// hardcoded.
    fn is_known_derivable(&self, db: &RoverDb) -> bool;

    /// The associated type named `name` of the trait or its super traits.
    fn find_associated_type(&self, db: &RoverDb, name: &str) -> Option<PsiNode<RsTypeAlias>>;

    /// The trait with the associated type `assoc_name` bound to `ty`.
    fn subst_assoc_type(
        &self,
        db: &RoverDb,
        assoc_name: &str,
        ty: Option<Ty>,
    ) -> BoundElement<PsiNode<RsTraitItem>>;

    /// The impls of the trait for some type.
    fn search_for_implementations(&self, db: &RoverDb) -> Vec<PsiNode<RsImplItem>>;

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon;
}

impl RsTraitItemExt for PsiNode<RsTraitItem> {
    fn lang_attribute(&self, db: &RoverDb) -> Option<String> {
        todo!()
    }

    fn is_auto(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_known_derivable(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn find_associated_type(&self, db: &RoverDb, name: &str) -> Option<PsiNode<RsTypeAlias>> {
        todo!()
    }

    fn subst_assoc_type(
        &self,
        db: &RoverDb,
        assoc_name: &str,
        ty: Option<Ty>,
    ) -> BoundElement<PsiNode<RsTraitItem>> {
        BoundElement::new(self.clone()).subst_assoc_type(db, assoc_name, ty)
    }

    fn search_for_implementations(&self, db: &RoverDb) -> Vec<PsiNode<RsImplItem>> {
        todo!()
    }

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon {
        todo!()
    }
}

/// The bound super traits of a trait: the bounds of the trait and the bounds of `Self` in its
/// where clause, without `?Sized`.
fn super_traits(
    db: &RoverDb,
    trait_: &PsiNode<RsTraitItem>,
) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
    todo!()
}

pub trait RsTraitItemBoundElementExt {
    /// The trait and its super traits, transitively, with `Self` substituted by `self_ty` and
    /// associated types inferred from those of the trait.
    fn get_flatten_hierarchy(
        &self,
        db: &RoverDb,
        self_ty: Option<&Ty>,
    ) -> Vec<BoundElement<PsiNode<RsTraitItem>>>;

    /// The associated types of the trait and its super traits.
    fn associated_types_transitively(&self, db: &RoverDb) -> Vec<PsiNode<RsTypeAlias>>;

    /// The bound trait with the associated type `assoc_name` bound to `ty`.
    fn subst_assoc_type(
        &self,
        db: &RoverDb,
        assoc_name: &str,
        ty: Option<Ty>,
    ) -> BoundElement<PsiNode<RsTraitItem>>;
}

impl RsTraitItemBoundElementExt for BoundElement<PsiNode<RsTraitItem>> {
    fn get_flatten_hierarchy(
        &self,
        db: &RoverDb,
        self_ty: Option<&Ty>,
    ) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        todo!()
    }

    fn associated_types_transitively(&self, db: &RoverDb) -> Vec<PsiNode<RsTypeAlias>> {
        todo!()
    }

    fn subst_assoc_type(
        &self,
        db: &RoverDb,
        assoc_name: &str,
        ty: Option<Ty>,
    ) -> BoundElement<PsiNode<RsTraitItem>> {
        todo!()
    }
}

/// The members of a trait declared, implemented and missing in an impl of the trait.
#[derive(Debug, Clone)]
pub struct TraitImplementationInfo {
    pub trait_: PsiNode<RsTraitItem>,
    pub trait_name: SmolStr,
    /// The trait members that exist after cfg expansion.
    pub declared: Vec<AnyRsAbstractable>,
    implemented: Vec<AnyRsAbstractable>,
    pub declared_by_name_and_type: FxHashMap<(SmolStr, SyntaxKind), AnyRsAbstractable>,
    pub implemented_by_name_and_type: FxHashMap<(SmolStr, SyntaxKind), AnyRsAbstractable>,
    /// The abstract trait members the impl does not implement.
    pub missing_implementations: Vec<AnyRsAbstractable>,
    /// The abstract trait members the impl implements.
    pub already_implemented: Vec<AnyRsAbstractable>,
}

impl TraitImplementationInfo {
    /// The info for an impl of a trait, `None` if the trait has no name or one of them has no
    /// members.
    pub fn create(
        db: &RoverDb,
        trait_: &PsiNode<RsTraitItem>,
        impl_: &PsiNode<RsImplItem>,
    ) -> Option<TraitImplementationInfo> {
        todo!()
    }

    pub fn implemented(&self) -> &[AnyRsAbstractable] {
        &self.implemented
    }
}

/// The named expanded members of `members`.
fn abstractable(db: &RoverDb, members: &PsiNode<RsMembers>) -> Vec<AnyRsAbstractable> {
    todo!()
}
