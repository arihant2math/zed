//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsStability.kt

/// Describes `#[stable]` or `#[unstable]` attribute in the Rust Stdlib.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsStability {
    Stable,
    Unstable,
}
