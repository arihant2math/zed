//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsCfgAttributeCompletionProvider.kt

use rover_core::lang_core::DbPsiPattern;
use rover_db::RoverDb;
use rover_syntax::pattern::ProcessingContext;

use crate::completion::lookup_elements::LookupElementsInsertionContextExt;
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertionContext,
};

/// Completes the options and operators of `cfg` conditions, see also
/// `RsCfgFeatureCompletionProvider`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsCfgAttributeCompletionProvider;

impl CompletionProvider for RsCfgAttributeCompletionProvider {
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

impl RsCompletionProvider for RsCfgAttributeCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        todo!()
    }
}

const NAME_OPTIONS: &[&str] = &["unix", "windows", "test", "debug_assertions"];

const NAME_VALUE_OPTIONS: &[&str] = &[
    "target_arch",
    "target_endian",
    "target_env",
    "target_family",
    "target_feature",
    "target_os",
    "target_pointer_width",
    "target_vendor",
    "feature",
    "panic",
];

const OPERATORS: &[&str] = &["all", "any", "not"];

fn already_has_value(context: &InsertionContext<'_>) -> bool {
    context.next_char_is('=')
}
