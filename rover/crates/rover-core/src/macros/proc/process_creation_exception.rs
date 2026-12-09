//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/proc/ProcessCreationException.kt

use std::io;

/// The proc macro expander process could not be started.
#[derive(Debug, thiserror::Error)]
#[error("failed to start the proc macro expander: {0}")]
pub struct ProcessCreationException(#[source] pub io::Error);
