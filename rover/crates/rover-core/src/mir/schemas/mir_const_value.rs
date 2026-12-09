//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirConstValue.kt

use crate::mir::schemas::MirScalar;

// https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_middle/src/mir/interpret/value.rs#L32
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MirConstValue {
    Scalar(MirScalar),
    ZeroSized,
}
