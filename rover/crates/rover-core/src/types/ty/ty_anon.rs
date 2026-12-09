//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyAnon.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsTraitItem, RsTraitType};

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsTraitItemBoundElementExt, RsTraitTypeExt};
use crate::types::bound_element::BoundElement;
use crate::types::ty::ty::{Ty, TyAnon};

impl TyAnon {
    /// `definition`, if given, must be an `impl Trait` type.
    pub fn new(
        db: &RoverDb,
        definition: Option<PsiNode<RsTraitType>>,
        traits: Vec<BoundElement<PsiNode<RsTraitItem>>>,
    ) -> TyAnon {
        debug_assert!(
            definition.as_ref().is_none_or(|it| it.is_impl(db)),
            "Can't construct TyAnon from non `impl Trait` definition {definition:?}"
        );
        TyAnon { definition, traits }
    }

    pub fn get_trait_bounds_transitively(
        &self,
        db: &RoverDb,
    ) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        let self_ty = Ty::from(self.clone());
        self.traits
            .iter()
            .flat_map(|it| it.get_flatten_hierarchy(db, Some(&self_ty)))
            .collect()
    }
}
