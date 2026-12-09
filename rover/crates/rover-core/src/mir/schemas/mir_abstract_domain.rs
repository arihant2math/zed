//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirAbstractDomain.kt

use crate::mir::schemas::{MirProjectionElem, PlaceElem};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MirAbstractType;

pub type MirAbstractElem = MirProjectionElem<MirAbstractType>;

impl PlaceElem {
    pub fn lift(&self) -> MirAbstractElem {
        match self {
            MirProjectionElem::Deref => MirProjectionElem::Deref,
            MirProjectionElem::Field { field_index, .. } => MirProjectionElem::Field {
                field_index: *field_index,
                elem: MirAbstractType,
            },
            MirProjectionElem::Index(index) => MirProjectionElem::Index(index.clone()),
            MirProjectionElem::ConstantIndex {
                offset,
                min_length,
                from_end,
            } => MirProjectionElem::ConstantIndex {
                offset: *offset,
                min_length: *min_length,
                from_end: *from_end,
            },
            MirProjectionElem::Downcast {
                name,
                variant_index,
            } => MirProjectionElem::Downcast {
                name: name.clone(),
                variant_index: *variant_index,
            },
        }
    }
}
