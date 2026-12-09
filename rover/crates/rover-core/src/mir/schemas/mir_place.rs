//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirPlace.kt

use rover_db::RoverDb;

use crate::mir::schemas::{MirLocal, MirProjectionElem};
use crate::thir::MirVariantIndex;
use crate::types::ty::Ty;

pub type PlaceElem = MirProjectionElem<Ty>;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MirPlace {
    pub local: MirLocal,
    pub projections: Vec<PlaceElem>,
}

impl MirPlace {
    pub fn new(local: MirLocal, projections: Vec<PlaceElem>) -> MirPlace {
        MirPlace { local, projections }
    }

    pub fn make_field(&self, field_index: usize, ty: Ty) -> MirPlace {
        let mut projections = self.projections.clone();
        projections.push(MirProjectionElem::Field {
            field_index,
            elem: ty,
        });
        MirPlace::new(self.local.clone(), projections)
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_middle/src/mir/tcx.rs#L135
    pub fn ty(&self, db: &RoverDb) -> MirPlaceTy {
        MirPlace::ty_from(db, &self.local, &self.projections)
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_middle/src/mir/tcx.rs#L119
    pub fn ty_from(db: &RoverDb, local: &MirLocal, projections: &[PlaceElem]) -> MirPlaceTy {
        projections.iter().fold(
            MirPlaceTy::from_ty(local.ty.clone()),
            |place_ty, element| place_ty.projection_ty(db, element),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MirPlaceTy {
    pub ty: Ty,
    /// Downcast to a particular variant of an enum or a generator, if included.
    pub variant_index: Option<MirVariantIndex>,
}

impl MirPlaceTy {
    pub fn new(ty: Ty, variant_index: Option<MirVariantIndex>) -> MirPlaceTy {
        MirPlaceTy { ty, variant_index }
    }

    pub fn from_ty(ty: Ty) -> MirPlaceTy {
        MirPlaceTy::new(ty, None)
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_middle/src/mir/tcx.rs#L57
    pub fn projection_ty(&self, db: &RoverDb, element: &PlaceElem) -> MirPlaceTy {
        assert!(
            self.variant_index.is_none() || matches!(element, MirProjectionElem::Field { .. }),
            "cannot use non field projection on downcasted place"
        );
        match element {
            MirProjectionElem::Field { elem, .. } => MirPlaceTy::from_ty(elem.clone()),
            MirProjectionElem::Deref => {
                let (ty, _) = self
                    .ty
                    .builtin_deref(db, None, true)
                    .expect("deref projection of non-dereferenceable ty");
                MirPlaceTy::from_ty(ty)
            }
            MirProjectionElem::Index(_) | MirProjectionElem::ConstantIndex { .. } => {
                let ty = self
                    .ty
                    .builtin_index()
                    .expect("index projection of non-indexable ty");
                MirPlaceTy::from_ty(ty)
            }
            MirProjectionElem::Downcast { variant_index, .. } => {
                MirPlaceTy::new(self.ty.clone(), Some(*variant_index))
            }
        }
    }
}
