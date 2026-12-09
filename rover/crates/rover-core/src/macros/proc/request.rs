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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        has_global_spans: Option<ExpnGlobals>,
    },
    ApiVersionCheck {},
}

/// The token ids of the def, call and mixed site spans, sent since
/// [`ProMacroExpanderVersion::HasGlobalSpans`](super::ProMacroExpanderVersion::HasGlobalSpans).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpnGlobals {
    pub def_site: u32,
    pub call_site: u32,
    pub mixed_site: u32,
}

impl ExpnGlobals {
    /// Tokens created by a proc macro at the def, call or mixed site are not mapped to the
    /// macro call, as with servers that predate global spans.
    pub const UNSPECIFIED: ExpnGlobals = ExpnGlobals {
        def_site: u32::MAX,
        call_site: u32::MAX,
        mixed_site: u32::MAX,
    };
}

impl Request {
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }
}
