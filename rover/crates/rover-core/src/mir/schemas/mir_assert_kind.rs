//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirAssertKind.kt

use crate::mir::schemas::MirOperand;
use crate::types::consts::const_::ArithmeticOp;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MirAssertKind {
    BoundsCheck {
        len: MirOperand,
        index: MirOperand,
    },
    OverflowNeg(MirOperand),
    Overflow {
        op: ArithmeticOp,
        left: MirOperand,
        right: MirOperand,
    },
    DivisionByZero(MirOperand),
    ReminderByZero(MirOperand),
}
