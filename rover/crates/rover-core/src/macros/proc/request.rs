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
        /// The spans referenced by the trees in the [`SpanMode::RustAnalyzer`] span mode,
        /// see [`SpanDataTable`](super::SpanDataTable).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        span_data_table: Vec<u32>,
    },
    ApiVersionCheck {},
    /// Configures the process the request is sent to. Supported since
    /// [`ProMacroExpanderVersion::RustAnalyzerSpanSupport`](super::ProMacroExpanderVersion::RustAnalyzerSpanSupport).
    SetConfig(ServerConfig),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ServerConfig {
    pub span_mode: SpanMode,
}

/// What the spans of the token trees exchanged with the server are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
pub enum SpanMode {
    /// Spans are token ids, see [`TokenIdSpans`](crate::macros::tt::TokenIdSpans).
    #[default]
    Id,
    /// Spans are indices into a table of rust-analyzer span data sent along with the trees,
    /// see [`SpanDataTable`](super::SpanDataTable).
    RustAnalyzer,
}

/// The spans of the def, call and mixed site, sent since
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
