//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/proc/Request.kt

use serde::{Deserialize, Serialize};

use crate::macros::tt::FlatTree;

/// A request to the proc macro server, serialized as one JSON line.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    ExpandMacro {
        macro_body: FlatTree,
        macro_name: String,
        attributes: Option<FlatTree>,
        lib: String,
        env: Vec<Vec<String>>,
        current_dir: Option<String>,
    },
    ApiVersionCheck {},
}

impl Request {
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }
}
