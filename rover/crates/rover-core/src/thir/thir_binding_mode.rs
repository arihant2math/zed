//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/thir/ThirBindingMode.kt

use crate::mir::schemas::MirBorrowKind;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ThirBindingMode {
    ByValue,
    ByRef { kind: MirBorrowKind },
}
