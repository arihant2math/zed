//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/building/PlaceBase.kt

use crate::mir::schemas::MirLocal;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaceBase {
    Local(MirLocal),
}
