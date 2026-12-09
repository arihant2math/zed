//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/building/NeedsTemporary.kt

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NeedsTemporary {
    No,
    Maybe,
}
