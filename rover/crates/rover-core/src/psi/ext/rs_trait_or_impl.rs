//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTraitOrImpl.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsImplItem, RsMembers, RsTraitItem, RsTypeAlias};
use rover_syntax::red::SyntaxToken;

use crate::psi::element::{PsiElement, PsiNode};
use crate::psi::ext::{
    AnyRsAbstractable, RsAttrProcMacroOwner, RsDocAndAttributeOwner, RsGenericDeclaration,
    RsInnerAttributeOwner, RsItemElement, RsMembersExt, RsOuterAttributeOwner,
    RsTypeDeclarationElement, RsUnsafetyOwner, RsVisibility, RsVisibilityOwner, RsVisible,
};
use crate::types::BoundElement;
use crate::types::ty::Ty;

/// A trait or an impl.
pub trait RsTraitOrImpl:
    RsItemElement
    + RsGenericDeclaration
    + RsAttrProcMacroOwner
    + RsInnerAttributeOwner
    + RsTypeDeclarationElement
{
    fn members(&self, db: &RoverDb) -> Option<PsiNode<RsMembers>>;

    /// The trait itself for a trait, the implemented trait with its generic arguments for a
    /// trait impl.
    fn implemented_trait(&self, db: &RoverDb) -> Option<BoundElement<PsiNode<RsTraitItem>>>;

    /// The associated types of the trait and its super traits, or of the impl and its
    /// implemented trait.
    fn associated_types_transitively(&self, db: &RoverDb) -> Vec<PsiNode<RsTypeAlias>>;
}

any_rs_enum! {
    $ dispatch_trait_or_impl;
    /// An IntelliJ-Rust `RsTraitOrImpl`.
    AnyRsTraitOrImpl {
        TraitItem(RsTraitItem) = TRAIT_ITEM,
        ImplItem(RsImplItem) = IMPL_ITEM,
    }
}

impl RsVisible for AnyRsTraitOrImpl {
    fn visibility(&self, db: &RoverDb) -> RsVisibility {
        dispatch_trait_or_impl!(self, |it| it.visibility(db))
    }

    fn is_public(&self, db: &RoverDb) -> bool {
        dispatch_trait_or_impl!(self, |it| it.is_public(db))
    }
}

impl RsVisibilityOwner for AnyRsTraitOrImpl {}

impl RsDocAndAttributeOwner for AnyRsTraitOrImpl {}

impl RsOuterAttributeOwner for AnyRsTraitOrImpl {}

impl RsInnerAttributeOwner for AnyRsTraitOrImpl {}

impl RsItemElement for AnyRsTraitOrImpl {}

impl RsGenericDeclaration for AnyRsTraitOrImpl {}

impl RsAttrProcMacroOwner for AnyRsTraitOrImpl {}

impl RsTypeDeclarationElement for AnyRsTraitOrImpl {
    fn declared_type(&self, db: &RoverDb) -> Ty {
        dispatch_trait_or_impl!(self, |it| it.declared_type(db))
    }
}

impl RsUnsafetyOwner for AnyRsTraitOrImpl {
    fn unsafe_(&self, db: &RoverDb) -> Option<SyntaxToken> {
        dispatch_trait_or_impl!(self, |it| it.unsafe_(db))
    }

    fn is_unsafe(&self, db: &RoverDb) -> bool {
        dispatch_trait_or_impl!(self, |it| it.is_unsafe(db))
    }
}

impl RsTraitOrImpl for AnyRsTraitOrImpl {
    fn members(&self, db: &RoverDb) -> Option<PsiNode<RsMembers>> {
        dispatch_trait_or_impl!(self, |it| RsTraitOrImpl::members(it, db))
    }

    fn implemented_trait(&self, db: &RoverDb) -> Option<BoundElement<PsiNode<RsTraitItem>>> {
        dispatch_trait_or_impl!(self, |it| it.implemented_trait(db))
    }

    fn associated_types_transitively(&self, db: &RoverDb) -> Vec<PsiNode<RsTypeAlias>> {
        dispatch_trait_or_impl!(self, |it| it.associated_types_transitively(db))
    }
}

pub trait RsTraitOrImplExt: RsTraitOrImpl {
    /// The members including those produced by macros.
    fn expanded_members(&self, db: &RoverDb) -> Vec<AnyRsAbstractable>;

    /// The members written in the trait or impl itself.
    fn explicit_members(&self, db: &RoverDb) -> Vec<AnyRsAbstractable>;
}

impl<T: RsTraitOrImpl + ?Sized> RsTraitOrImplExt for T {
    fn expanded_members(&self, db: &RoverDb) -> Vec<AnyRsAbstractable> {
        self.members(db)
            .map(|members| members.expanded_members(db))
            .unwrap_or_default()
    }

    fn explicit_members(&self, db: &RoverDb) -> Vec<AnyRsAbstractable> {
        self.members(db)
            .map(|members| members.stub_children_of_type(db))
            .unwrap_or_default()
    }
}
