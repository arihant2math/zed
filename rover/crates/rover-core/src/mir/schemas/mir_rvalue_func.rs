//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirRvalueFunc.kt

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MirRvalueFunc {
    Into,
    AsRvalue,
}
