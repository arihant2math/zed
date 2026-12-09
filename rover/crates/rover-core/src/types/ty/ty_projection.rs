//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyProjection.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsTraitItem, RsTypeAlias};

use crate::psi::element::PsiNode;
use crate::types::bound_element::BoundElement;
use crate::types::trait_ref::TraitRef;
use crate::types::ty::ty::{Ty, TyProjection};

impl TyProjection {
    /// `<Self as Trait>::Target` for an associated type `target` declared in a trait.
    pub fn value_of(db: &RoverDb, target: BoundElement<PsiNode<RsTypeAlias>>) -> TyProjection {
        todo!()
    }

    /// `<type_ as Trait>::Target` for an associated type `target` declared in a trait.
    pub fn value_of_with_type(
        db: &RoverDb,
        type_: Ty,
        target: BoundElement<PsiNode<RsTypeAlias>>,
    ) -> TyProjection {
        todo!()
    }

    /// `<type_ as trait_>::Target`; `target` must be declared in `trait_`.
    pub fn value_of_with_trait(
        db: &RoverDb,
        type_: Ty,
        trait_: BoundElement<PsiNode<RsTraitItem>>,
        target: BoundElement<PsiNode<RsTypeAlias>>,
    ) -> TyProjection {
        todo!()
    }

    /// The underlying trait reference, e.g. `T: Iterator` for `<T as Iterator>::Item`.
    pub fn trait_ref(&self) -> TraitRef {
        TraitRef {
            self_ty: self.type_.clone(),
            trait_: self.trait_.clone(),
        }
    }

    /// The values of the generic parameters of the associated type, in declaration order.
    pub fn type_arguments(&self, db: &RoverDb) -> Vec<Ty> {
        todo!()
    }
}
