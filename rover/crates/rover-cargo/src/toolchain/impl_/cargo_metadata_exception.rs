//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/impl/CargoMetadataException.kt

/// `cargo metadata` reported a project which can't be loaded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct CargoMetadataException(pub String);
