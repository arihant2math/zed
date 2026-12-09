//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/building/BreakableTarget.kt

use crate::types::regions::Scope;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BreakableTarget {
    Break { scope: Scope },
}
