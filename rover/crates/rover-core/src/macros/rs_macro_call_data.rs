//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/RsMacroCallData.kt

use indexmap::IndexMap;
use rover_db::RoverDb;

use crate::macros::macro_call_body::MacroCallBody;
use crate::psi::completion_utils::original_element;
use crate::psi::ext::{AnyRsPossibleMacroCall, RsElementExt, RsPossibleMacroCallBodyExt};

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

    /// The data of `call`, with the environment of its Cargo package. Calls that have an
    /// original element (see [`original_element`]) additionally see
    /// `RUST_IDE_PROC_MACRO_COMPLETION=1` and `RUST_IDE_PROC_MACRO_COMPLETION_DUMMY_IDENTIFIER`.
    /// `None` if the call has no body.
    pub fn from_psi(db: &RoverDb, call: &AnyRsPossibleMacroCall) -> Option<RsMacroCallData> {
        let macro_body = call.macro_body(db)?;
        let is_completion = original_element(db, call).is_some();
        let mut env: IndexMap<String, String> = call
            .containing_cargo_package(db)
            .map(|package| {
                let mut env: Vec<_> = package.env().iter().collect();
                env.sort();
                env.into_iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect()
            })
            .unwrap_or_default();
        if is_completion {
            env.insert("RUST_IDE_PROC_MACRO_COMPLETION".to_owned(), "1".to_owned());
            env.insert(
                "RUST_IDE_PROC_MACRO_COMPLETION_DUMMY_IDENTIFIER".to_owned(),
                DUMMY_IDENTIFIER_TRIMMED.to_owned(),
            );
        }
        Some(RsMacroCallData::new(macro_body, env))
    }
}
