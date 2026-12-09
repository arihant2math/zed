//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsPrimitiveTypeCompletionProvider.kt

use std::sync::LazyLock;

use rover_core::lang_core::DbPsiPattern;
use rover_core::types::ty::{TyFloat, TyInteger};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsTypeReference;
use rover_syntax::pattern::{ProcessingContext, psi_element, psi_element_of};

use crate::completion::lookup_elements::LookupElementsLookupElementExt;
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::completion::rs_lookup_element::KeywordKind;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, LookupElement,
};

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
        _db: &RoverDb,
        _parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        for &primitive in PRIMITIVES.iter() {
            result.add_element(
                LookupElement::create(primitive)
                    .bold()
                    .to_keyword_element(KeywordKind::Keyword),
            );
        }
    }
}

impl RsCompletionProvider for RsPrimitiveTypeCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        psi_element()
            .with_super_parent(2, psi_element_of::<RsTypeReference>())
            .with("FirstChild", |element| {
                element.prev_sibling_or_token().is_none()
            })
            .into()
    }
}
