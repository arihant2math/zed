//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsFragmentSpecifierCompletionProvider.kt

use rover_core::lang_core::DbPsiPattern;
use rover_core::macros::decl::FragmentKind;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMacroBinding;
use rover_syntax::pattern::{ProcessingContext, psi_element, psi_element_of};

use crate::completion::lookup_elements::LookupElementsLookupElementExt;
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::completion::rs_lookup_element::KeywordKind;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, LookupElement,
};

/// Completes the fragment specifiers of `macro_rules!` bindings: `$x:expr`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsFragmentSpecifierCompletionProvider;

impl CompletionProvider for RsFragmentSpecifierCompletionProvider {
    fn add_completion_variants(
        &self,
        _db: &RoverDb,
        _parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        for kind in FragmentKind::kinds() {
            result.add_element(
                LookupElement::create(kind)
                    .bold()
                    .to_keyword_element(KeywordKind::Keyword),
            );
        }
    }
}

impl RsCompletionProvider for RsFragmentSpecifierCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        psi_element()
            .with_parent(psi_element_of::<RsMacroBinding>())
            .into()
    }
}
