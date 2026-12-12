//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyTypeParameter.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsTraitItem, RsTypeParameter};
use smol_str::SmolStr;

use crate::psi::element::{FromPsiNode, PsiElement, PsiNode};
use crate::psi::ext::{
    AnyRsTraitOrImpl, RsNamedElement, RsPolyboundExt, RsTraitItemBoundElementExt, RsTraitOrImpl,
    RsTraitRefExt, RsTypeParameterExt,
};
use crate::types::bound_element::BoundElement;
use crate::types::infer::TyLoweringExt;
use crate::types::regions::region::Region;
use crate::types::ty::ty::{TyTypeParameter, TypeParameter};

impl TyTypeParameter {
    pub fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        self.parameter.name(db)
    }

    /// The lifetime bounds of the parameter, e.g. `'a` for `T: 'a`.
    pub fn region_bounds(&self, db: &RoverDb) -> Vec<Region> {
        match &self.parameter {
            TypeParameter::Self_ => Vec::new(),
            TypeParameter::Named(parameter) => region_bounds(db, parameter),
        }
    }

    #[deprecated(note = "use `ImplLookup::get_env_bound_transitively_for`")]
    pub fn get_trait_bounds_transitively(
        &self,
        db: &RoverDb,
    ) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        self.trait_bounds(db)
            .iter()
            .flat_map(|it| it.get_flatten_hierarchy(db, None))
            .collect()
    }

    /// The declared trait bounds: those of a named parameter, or the implemented trait of the
    /// item a `Self` parameter belongs to.
    fn trait_bounds(&self, db: &RoverDb) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        match &self.parameter {
            TypeParameter::Self_ => self
                .trait_or_impl
                .as_ref()
                .and_then(|item| AnyRsTraitOrImpl::from_psi_node(item.psi()))
                .and_then(|item| item.implemented_trait(db))
                .into_iter()
                .collect(),
            TypeParameter::Named(parameter) => trait_bounds(db, parameter),
        }
    }
}

impl TypeParameter {
    pub fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        match self {
            TypeParameter::Self_ => Some(SmolStr::new_inline("Self")),
            TypeParameter::Named(parameter) => parameter.name(db),
        }
    }
}

/// The resolved trait bounds of `parameter`, ignoring `?Sized`-like bounds.
fn trait_bounds(
    db: &RoverDb,
    parameter: &PsiNode<RsTypeParameter>,
) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
    parameter
        .bounds(db)
        .into_iter()
        .filter(|it| !it.relaxes_sized(db))
        .filter_map(|it| it.bound(db)?.trait_ref(db)?.resolve_to_bound_trait(db))
        .collect()
}

fn region_bounds(db: &RoverDb, parameter: &PsiNode<RsTypeParameter>) -> Vec<Region> {
    parameter
        .bounds(db)
        .into_iter()
        .filter_map(|it| Some(it.bound(db)?.lifetime(db)?.resolve(db)))
        .collect()
}
