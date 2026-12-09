//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/RsMacroCallData.kt

use indexmap::IndexMap;
use rover_db::RoverDb;

use crate::macros::macro_call_body::MacroCallBody;
use crate::psi::ext::AnyRsPossibleMacroCall;

/// IntelliJ's `CompletionUtil.DUMMY_IDENTIFIER_TRIMMED`, the identifier completion inserts at the
/// caret of the completion copy of a file.
const DUMMY_IDENTIFIER_TRIMMED: &str = "IntellijIdeaRulezzz";

/// A macro call as needed to expand it: the call body and the compile-time environment
/// variables visible to procedural macros.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RsMacroCallData {
    pub macro_body: MacroCallBody,
    pub env: IndexMap<String, String>,
}

impl RsMacroCallData {
    pub fn new(macro_body: MacroCallBody, env: IndexMap<String, String>) -> RsMacroCallData {
        RsMacroCallData { macro_body, env }
    }

    /// The data of `call`, with the environment of its Cargo package. Calls in a completion
    /// copy of a file additionally see `RUST_IDE_PROC_MACRO_COMPLETION=1` and
    /// `RUST_IDE_PROC_MACRO_COMPLETION_DUMMY_IDENTIFIER`. `None` if the call has no body.
    pub fn from_psi(db: &RoverDb, call: &AnyRsPossibleMacroCall) -> Option<RsMacroCallData> {
        todo!()
    }
}
