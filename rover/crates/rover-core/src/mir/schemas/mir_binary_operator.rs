//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirBinaryOperator.kt

use crate::types::consts::const_::{
    ArithmeticOp, BinaryOperator, BoolOp, ComparisonOp, EqualityOp,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MirBinaryOperator {
    Arithmetic(ArithmeticOp),
    Equality(EqualityOp),
    Comparison(ComparisonOp),
    Offset,
}

impl MirBinaryOperator {
    pub fn underlying_op(&self) -> Option<BinaryOperator> {
        match *self {
            MirBinaryOperator::Arithmetic(op) => Some(BinaryOperator::Arithmetic(op)),
            MirBinaryOperator::Equality(op) => Some(BinaryOperator::Bool(BoolOp::Equality(op))),
            MirBinaryOperator::Comparison(op) => Some(BinaryOperator::Bool(BoolOp::Comparison(op))),
            MirBinaryOperator::Offset => None,
        }
    }
}

pub trait MirBinaryOperatorExt {
    /// The MIR operator for a source operator, `None` for logic and assignment operators which
    /// are lowered to control flow and assignments.
    fn to_mir(&self) -> Option<MirBinaryOperator>;
}

impl MirBinaryOperatorExt for BinaryOperator {
    fn to_mir(&self) -> Option<MirBinaryOperator> {
        match *self {
            BinaryOperator::Arithmetic(op) => Some(MirBinaryOperator::Arithmetic(op)),
            BinaryOperator::Bool(BoolOp::Equality(op)) => Some(MirBinaryOperator::Equality(op)),
            BinaryOperator::Bool(BoolOp::Comparison(op)) => Some(MirBinaryOperator::Comparison(op)),
            BinaryOperator::Bool(BoolOp::Logic(_)) | BinaryOperator::Assignment(_) => {
                tracing::error!("{self:?} cannot be a mir operator");
                None
            }
        }
    }
}
