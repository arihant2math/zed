//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/proc/Response.kt

use serde::{Deserialize, Serialize};

use super::request::ServerConfig;
use crate::macros::tt::FlatTree;

/// A response of the proc macro server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Response {
    ExpandMacro(Result<FlatTree, PanicMessage>),
    ApiVersionCheck(i64),
    SetConfig(ServerConfig),
    /// The expansion in the [`SpanMode::RustAnalyzer`](super::SpanMode::RustAnalyzer) span
    /// mode, together with the spans the proc macro created.
    ExpandMacroExtended(Result<ExpandMacroExtended, PanicMessage>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpandMacroExtended {
    pub tree: FlatTree,
    /// The span data table of the request extended with the spans created by the proc macro.
    pub span_data_table: Vec<u32>,
    /// The files the proc macro read with `proc_macro::tracked_path::path`. Reported by the
    /// bidirectional protocol only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracked_paths: Vec<String>,
}

/// A panic in a procedural macro, reported by the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PanicMessage {
    pub message: String,
}
