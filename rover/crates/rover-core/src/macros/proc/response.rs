//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/proc/Response.kt

use serde::{Deserialize, Serialize};

use crate::macros::tt::FlatTree;

/// A response of the proc macro server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Response {
    ExpandMacro(Result<FlatTree, PanicMessage>),
    ApiVersionCheck(i64),
}

/// A panic in a procedural macro, reported by the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PanicMessage {
    pub message: String,
}
