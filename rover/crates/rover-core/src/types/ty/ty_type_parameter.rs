//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyTypeParameter.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsTraitItem, RsTypeParameter};
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::types::bound_element::BoundElement;
use crate::types::regions::region::Region;
use crate::types::ty::ty::{TyTypeParameter, TypeParameter};

impl TyTypeParameter {
    pub fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        self.parameter.name(db)
    }

    /// The lifetime bounds of the parameter, e.g. `'a` for `T: 'a`.
    pub fn region_bounds(&self, db: &RoverDb) -> Vec<Region> {
        todo!()
    }

    #[deprecated(note = "use `ImplLookup::get_env_bound_transitively_for`")]
    pub fn get_trait_bounds_transitively(
        &self,
        db: &RoverDb,
    ) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        todo!()
    }

    /// The declared trait bounds: those of a named parameter, or the implemented trait of the
    /// item a `Self` parameter belongs to.
    fn trait_bounds(&self, db: &RoverDb) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        todo!()
    }
}

impl TypeParameter {
    pub fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        todo!()
    }
}

/// The resolved trait bounds of `parameter`, ignoring `?Sized`-like bounds.
fn trait_bounds(
    db: &RoverDb,
    parameter: &PsiNode<RsTypeParameter>,
) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
    todo!()
}

fn region_bounds(db: &RoverDb, parameter: &PsiNode<RsTypeParameter>) -> Vec<Region> {
    todo!()
}
