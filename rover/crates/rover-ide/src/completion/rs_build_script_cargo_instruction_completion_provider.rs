//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsBuildScriptCargoInstructionCompletionProvider.kt

use rover_base::user_data::Key;
use rover_core::lang_core::DbPsiPattern;
use rover_db::RoverDb;
use rover_syntax::literal::RsLiteralKind;
use rover_syntax::pattern::ProcessingContext;

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};

/// Completes the `cargo:` instructions printed by build scripts:
/// `println!("cargo:rerun-if-changed=...")`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsBuildScriptCargoInstructionCompletionProvider;

impl CompletionProvider for RsBuildScriptCargoInstructionCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        todo!()
    }
}

impl RsCompletionProvider for RsBuildScriptCargoInstructionCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        todo!()
    }
}

/// The string literal holding the instruction, saved by the pattern.
static CARGO_INSTRUCTION_KEY: Key<RsLiteralKind> = Key::new("CARGO_INSTRUCTION");

const CARGO_INSTRUCTION_PREFIX: &str = "cargo:";

const CARGO_INSTRUCTIONS: &[&str] = &[
    "rerun-if-changed",
    "rerun-if-env-changed",
    "rustc-link-arg",
    "rustc-link-arg-bin",
    "rustc-link-arg-bins",
    "rustc-link-arg-tests",
    "rustc-link-arg-examples",
    "rustc-link-arg-benches",
    "rustc-link-lib",
    "rustc-link-search",
    "rustc-flags",
    "rustc-cfg",
    "rustc-env",
    "rustc-cdylib-link-arg",
    "warning",
];
