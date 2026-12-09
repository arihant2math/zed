//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsPrimitiveTypeCompletionProvider.kt

use std::sync::LazyLock;

use rover_core::lang_core::DbPsiPattern;
use rover_core::types::ty::{TyFloat, TyInteger};
use rover_db::RoverDb;
use rover_syntax::pattern::ProcessingContext;

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};

/// Completes the names of primitive types at the beginning of type references.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsPrimitiveTypeCompletionProvider;

static PRIMITIVES: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    TyInteger::NAMES
        .into_iter()
        .chain(TyFloat::NAMES)
        .chain(["bool", "str", "char"])
        .collect()
});

impl CompletionProvider for RsPrimitiveTypeCompletionProvider {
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

impl RsCompletionProvider for RsPrimitiveTypeCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        todo!()
    }
}
