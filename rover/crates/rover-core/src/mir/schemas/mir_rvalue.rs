//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirRvalue.kt

use crate::mir::schemas::{MirBinaryOperator, MirBorrowKind, MirOperand, MirPlace};
use crate::thir::MirVariantIndex;
use crate::types::consts::const_::{Const, UnaryOperator};
use crate::types::ty::{AnyRsStructOrEnumItemElement, Ty};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MirRvalue {
    Use(MirOperand),
    UnaryOpUse {
        op: UnaryOperator,
        operand: MirOperand,
    },
    BinaryOpUse {
        op: MirBinaryOperator,
        left: MirOperand,
        right: MirOperand,
    },
    CheckedBinaryOpUse {
        op: MirBinaryOperator,
        left: MirOperand,
        right: MirOperand,
    },
    NullaryOpUse,
    Aggregate {
        operands: Vec<MirOperand>,
        kind: AggregateKind,
    },
    Repeat {
        operand: MirOperand,
        count: Const,
    },
    Ref {
        borrow_kind: MirBorrowKind,
        place: MirPlace,
    },
    Len(MirPlace),
    ThreadLocalRef,
    AddressOf,
    Discriminant(MirPlace),
    CopyForDeref,
    Cast {
        operand: MirOperand,
        ty: Ty,
        kind: CastKind,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AggregateKind {
    Array {
        ty: Ty,
    },
    Tuple,
    Adt {
        definition: AnyRsStructOrEnumItemElement,
        variant_index: MirVariantIndex,
        ty: Ty,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CastKind {
    IntToInt,
}
