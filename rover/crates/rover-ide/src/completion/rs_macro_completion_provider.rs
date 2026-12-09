//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsMacroCompletionProvider.kt

use rover_base::user_data::Key;
use rover_core::lang_core::DbPsiPattern;
use rover_db::RoverDb;
use rover_syntax::pattern::ProcessingContext;

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};

/// Completes macros in an incomplete macro call outside of functions and other code blocks:
///
/// ```rust,ignore
/// thread_lo/*caret*/
/// std::thread_lo/*caret*/
/// fn main() {}
/// ```
///
/// The path is completed in an expression code fragment `path!()`, so that only macros are
/// suggested.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsMacroCompletionProvider;

impl CompletionProvider for RsMacroCompletionProvider {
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

impl RsCompletionProvider for RsMacroCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        todo!()
    }
}

const MAXIMUM_SUPPORTED_SEGMENTS: usize = 10;

/// Set on the root of an expression code fragment to complete out-of-scope items in it, which
/// is otherwise not done in expression code fragments.
pub static FORCE_OUT_OF_SCOPE_COMPLETION: Key<bool> = Key::new("FORCE_OUT_OF_SCOPE_COMPLETION");
