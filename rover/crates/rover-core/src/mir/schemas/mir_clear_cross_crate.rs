//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirClearCrossCrate.kt

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MirClearCrossCrate<T> {
    Clear,
    Set(T),
}
