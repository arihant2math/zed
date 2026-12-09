//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirLocalForNode.kt

use crate::mir::schemas::MirLocal;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MirLocalForNode {
    One(MirLocal),
    ForGuard {
        ref_for_guard: MirLocal,
        for_arm_body: MirLocal,
    },
}
