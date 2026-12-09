//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirBlockTailInfo.kt

use crate::mir::schemas::MirSpan;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MirBlockTailInfo {
    pub tail_result_is_ignored: bool,
    pub span: MirSpan,
}

impl MirBlockTailInfo {
    pub fn new(tail_result_is_ignored: bool, span: MirSpan) -> MirBlockTailInfo {
        MirBlockTailInfo {
            tail_result_is_ignored,
            span,
        }
    }
}
