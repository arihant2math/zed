//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirBorrowKind.kt

use crate::types::ty::AutoBorrowMutability;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MirBorrowKind {
    Shared,
    Shallow,
    Unique,
    Mut { allow_two_phase_borrow: bool },
}

impl MirBorrowKind {
    pub fn allow_two_phase_borrow(&self) -> bool {
        match *self {
            MirBorrowKind::Mut {
                allow_two_phase_borrow,
            } => allow_two_phase_borrow,
            _ => false,
        }
    }
}

pub trait MirBorrowKindExt {
    fn to_borrow_kind(self) -> MirBorrowKind;
}

impl MirBorrowKindExt for AutoBorrowMutability {
    fn to_borrow_kind(self) -> MirBorrowKind {
        match self {
            AutoBorrowMutability::Immutable => MirBorrowKind::Shared,
            AutoBorrowMutability::Mutable {
                allow_two_phase_borrow,
            } => MirBorrowKind::Mut {
                allow_two_phase_borrow,
            },
        }
    }
}
