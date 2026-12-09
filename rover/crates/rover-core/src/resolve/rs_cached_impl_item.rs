//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/RsCachedImplItem.kt

use std::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock};

use rover_db::RoverDb;
use rover_db::cache::Deps;
use rover_syntax::generated::nodes::{RsImplItem, RsTraitItem, RsTraitRef};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::crate_::CrateRef;
use crate::psi::element::{PsiNode, RsElement};
use crate::psi::ext::AnyRsAbstractable;
use crate::resolve::impl_lookup::TraitImplSource;
use crate::types::bound_element::BoundElement;
use crate::types::consts::const_::CtConstParameter;
use crate::types::ty::{Ty, TyTypeParameter};

/// The self type of an impl together with the type and const parameters of the impl.
pub type ImplTypeAndGenerics = (Ty, Vec<TyTypeParameter>, Vec<CtConstParameter>);

/// Impl and trait members grouped by name.
pub type MembersByName = FxHashMap<SmolStr, Vec<AnyRsAbstractable>>;

/// Used for optimization purposes, to reduce access to cache and PSI tree in some very hot
/// places, [`ImplLookup`](crate::resolve::ImplLookup) candidate assembly and associated item
/// processing in particular.
#[derive(Debug)]
pub struct RsCachedImplItem {
    pub impl_: PsiNode<RsImplItem>,
    trait_ref: Option<PsiNode<RsTraitRef>>,
    pub containing_crates: Vec<CrateRef>,
    pub is_valid: bool,
    pub is_negative_impl: bool,
    implemented_trait: OnceLock<Option<BoundElement<PsiNode<RsTraitItem>>>>,
    type_and_generics: OnceLock<Option<ImplTypeAndGenerics>>,
    impl_and_trait_expanded_members: OnceLock<Arc<MembersByName>>,
}

impl RsCachedImplItem {
    pub fn new(db: &RoverDb, impl_: PsiNode<RsImplItem>) -> RsCachedImplItem {
        todo!()
    }

    pub fn is_inherent(&self) -> bool {
        self.trait_ref.is_none()
    }

    /// The trait of `impl Trait for Foo`. A result computed during a recursive computation of
    /// the same value is not cached.
    pub fn implemented_trait(&self, db: &RoverDb) -> Option<BoundElement<PsiNode<RsTraitItem>>> {
        todo!()
    }

    pub fn type_and_generics(&self, db: &RoverDb) -> Option<&ImplTypeAndGenerics> {
        todo!()
    }

    /// For `impl T for Foo` returns union of impl members and trait `T` members that are not
    /// overridden by the impl.
    pub fn impl_and_trait_expanded_members(&self, db: &RoverDb) -> Arc<MembersByName> {
        todo!()
    }

    pub fn explicit_impl(self: &Arc<RsCachedImplItem>) -> TraitImplSource {
        TraitImplSource::ExplicitImpl(Arc::clone(self))
    }

    pub fn for_impl(db: &RoverDb, impl_: &PsiNode<RsImplItem>) -> Arc<RsCachedImplItem> {
        todo!()
    }

    /// Pairs `cached_impl` with the dependencies of a value cached for `psi`: the structure
    /// of the workspace or of the dependencies (depending on the origin of
    /// `containing_crate`), plus the tree of `psi` if it is not a physical file.
    pub fn to_cached_result<T>(
        db: &RoverDb,
        psi: &impl RsElement,
        containing_crate: Option<&CrateRef>,
        cached_impl: T,
    ) -> (T, Deps) {
        todo!()
    }
}

impl PartialEq for RsCachedImplItem {
    fn eq(&self, other: &RsCachedImplItem) -> bool {
        self.impl_ == other.impl_
    }
}

impl Eq for RsCachedImplItem {}

impl Hash for RsCachedImplItem {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.impl_.hash(state);
    }
}
