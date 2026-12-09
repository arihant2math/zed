//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirTyples.kt

use crate::mir::utils::UtilsTyExt;
use crate::types::ty::{Mutability, Ty};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MirCastTy {
    Int(MirIntTy),
    Float,
    FnPtr,
    Pointer { ty: Ty, mutability: Mutability },
    DynStar,
}

impl MirCastTy {
    pub fn from(ty: &Ty) -> Option<MirCastTy> {
        if ty.is_signed() {
            Some(MirCastTy::Int(MirIntTy::I))
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MirIntTy {
    U(MirUintTy),
    I,
    CEnum,
    Bool,
    Char,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MirUintTy {
    Usize,
    U8,
    U16,
    U32,
    U64,
    U128,
}
