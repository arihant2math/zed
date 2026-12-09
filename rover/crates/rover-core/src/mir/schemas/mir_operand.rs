//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirOperand.kt

use crate::mir::schemas::{MirConstant, MirPlace};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MirOperand {
    Constant(MirConstant),
    Move(MirPlace),
    Copy(MirPlace),
}

impl MirOperand {
    pub fn to_copy(&self) -> MirOperand {
        match self {
            MirOperand::Move(place) => MirOperand::Copy(place.clone()),
            MirOperand::Constant(_) | MirOperand::Copy(_) => self.clone(),
        }
    }
}
