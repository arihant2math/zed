//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/RsCfgFeatureCompletionProvider.kt

use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_db::RoverDb;
use rover_ide::completion::rs_completion_provider::RsCompletionProvider;
use rover_ide::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet, LookupElement};
use rover_syntax::pattern::ProcessingContext;
use rover_syntax::toml_syntax::TomlKeySegment;

/// Completes cargo features in Rust cfg attributes:
/// ```rust,ignore
/// #[cfg(feature = "<caret>")]
/// fn foo() {}
/// ```
///
/// See `RsCfgFeatureReferenceProvider`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsCfgFeatureCompletionProvider;

impl CompletionProvider for RsCfgFeatureCompletionProvider {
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

impl RsCompletionProvider for RsCfgFeatureCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        RsPsiPattern::inside_any_cfg_flag_value("feature").into()
    }
}

/// A feature item quoted by `RustStringLiteralInsertionHandler` unless inserted into a string
/// literal.
fn rust_lookup_element_for_feature(feature: &TomlKeySegment) -> LookupElement {
    todo!()
}
