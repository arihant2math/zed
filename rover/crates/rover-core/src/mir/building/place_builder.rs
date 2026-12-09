//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/building/PlaceBuilder.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsEnumItem;

use crate::mir::building::PlaceBase;
use crate::mir::schemas::{MirLocal, MirPlace, MirProjectionElem, PlaceElem};
use crate::psi::element::PsiNode;
use crate::psi::ext::{RsEnumItemExt, RsNamedElement};
use crate::thir::{MirFieldIndex, MirVariantIndex};
use crate::types::ty::Ty;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceBuilder {
    base: PlaceBase,
    projections: Vec<PlaceElem>,
}

impl PlaceBuilder {
    pub fn new(local: MirLocal) -> PlaceBuilder {
        PlaceBuilder {
            base: PlaceBase::Local(local),
            projections: Vec::new(),
        }
    }

    pub fn to_place(&self) -> MirPlace {
        self.try_to_place()
            .expect("invariant: local-based place builder always resolves")
    }

    pub fn try_to_place(&self) -> Option<MirPlace> {
        match &self.base {
            PlaceBase::Local(local) => Some(MirPlace {
                local: local.clone(),
                projections: self.projections.clone(),
            }),
        }
    }

    pub fn field(self, field_index: MirFieldIndex, ty: Ty) -> PlaceBuilder {
        self.project(MirProjectionElem::Field {
            field_index,
            elem: ty,
        })
    }

    pub fn index(self, index: MirLocal) -> PlaceBuilder {
        self.project(MirProjectionElem::Index(index))
    }

    pub fn project(mut self, element: PlaceElem) -> PlaceBuilder {
        self.projections.push(element);
        self
    }

    pub fn clone_project(&self, element: PlaceElem) -> PlaceBuilder {
        self.clone().project(element)
    }

    pub fn deref(self) -> PlaceBuilder {
        self.project(MirProjectionElem::Deref)
    }

    pub fn downcast(
        self,
        db: &RoverDb,
        item: &PsiNode<RsEnumItem>,
        variant_index: MirVariantIndex,
    ) -> PlaceBuilder {
        let variants = item.variants(db);
        let name = variants[variant_index].name(db);
        self.project(MirProjectionElem::Downcast {
            name,
            variant_index,
        })
    }
}
