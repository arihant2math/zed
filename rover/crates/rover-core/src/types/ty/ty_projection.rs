//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyProjection.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsTraitItem, RsTypeAlias};

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsAbstractableExt, RsAbstractableOwner, RsGenericDeclarationExt};
use crate::types::bound_element::BoundElement;
use crate::types::trait_ref::TraitRef;
use crate::types::ty::ty::{Ty, TyProjection, TyTypeParameter};

impl TyProjection {
    /// `<Self as Trait>::Target` for an associated type `target` declared in a trait.
    pub fn value_of(db: &RoverDb, target: BoundElement<PsiNode<RsTypeAlias>>) -> TyProjection {
        TyProjection::value_of_with_type(db, Ty::from(TyTypeParameter::self_()), target)
    }

    /// `<type_ as Trait>::Target` for an associated type `target` declared in a trait.
    pub fn value_of_with_type(
        db: &RoverDb,
        type_: Ty,
        target: BoundElement<PsiNode<RsTypeAlias>>,
    ) -> TyProjection {
        let RsAbstractableOwner::Trait(trait_) = target.element.owner(db) else {
            panic!(
                "Tried to construct an associated type from RsTypeAlias declared out of a trait"
            );
        };
        let trait_ = trait_.with_default_subst(db);
        TyProjection::value_of_with_trait(db, type_, trait_, target)
    }

    /// `<type_ as trait_>::Target`; `target` must be declared in `trait_`.
    pub fn value_of_with_trait(
        db: &RoverDb,
        type_: Ty,
        trait_: BoundElement<PsiNode<RsTraitItem>>,
        target: BoundElement<PsiNode<RsTypeAlias>>,
    ) -> TyProjection {
        debug_assert!(
            matches!(
                target.element.owner(db),
                RsAbstractableOwner::Trait(owner) if owner == trait_.element
            ),
            "The associated type is not declared in the trait"
        );
        TyProjection {
            type_,
            trait_,
            target,
        }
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
        self.target
            .element
            .type_parameters(db)
            .iter()
            .map(|it| {
                self.type_parameter_values()
                    .get_rs_type_parameter(db, it)
                    .cloned()
                    .unwrap_or_else(Ty::unknown)
            })
            .collect()
    }
}
