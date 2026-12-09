//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyTraitObject.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsTraitItem;

use crate::psi::element::PsiNode;
use crate::types::bound_element::BoundElement;
use crate::types::ty::ty::{Ty, TyTraitObject};

impl TyTraitObject {
    /// `dyn Trait` with the trait's own generic parameters as arguments.
    pub fn value_of(db: &RoverDb, trait_: &PsiNode<RsTraitItem>) -> TyTraitObject {
        todo!()
    }

    /// The values of the generic parameters of all the traits, in declaration order.
    pub fn type_arguments(&self, db: &RoverDb) -> Vec<Ty> {
        todo!()
    }

    pub fn get_trait_bounds_transitively(
        &self,
        db: &RoverDb,
    ) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        todo!()
    }

    /// The single trait of the object, or its single non-auto trait, e.g. `Foo` for
    /// `dyn Foo + Send`.
    pub fn base_trait(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        todo!()
    }

    pub fn has_non_auto_trait(&self, db: &RoverDb) -> bool {
        todo!()
    }
}
