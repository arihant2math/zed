//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsVisRestrictionCompletionProvider.kt

use rover_base::icons::RsIcons;
use rover_core::lang_core::DbPsiPattern;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsPath, RsVisRestriction};
use rover_syntax::pattern::{ProcessingContext, psi_element_of, psi_element_of_kind};

use crate::completion::lookup_elements::LookupElementsLookupElementExt;
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::completion::rs_lookup_element::KeywordKind;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, LookupElement,
};

/// Provides completion inside a visibility restriction: `pub(<here>)`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsVisRestrictionCompletionProvider;

impl CompletionProvider for RsVisRestrictionCompletionProvider {
    fn add_completion_variants(
        &self,
        _db: &RoverDb,
        parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        for name in ["crate", "super", "self"] {
            result.add_element(
                LookupElement::create(name)
                    .with_icon(RsIcons::MODULE)
                    .bold()
                    .to_keyword_element(KeywordKind::Keyword),
            );
        }
        let restriction = parameters
            .position
            .parent()
            .and_then(|path| path.parent())
            .and_then(RsVisRestriction::cast);
        if restriction.is_none_or(|it| it.in_().is_none()) {
            result.add_element(LookupElement::create("in ").with_presentable_text("in"));
        }
    }
}

impl RsCompletionProvider for RsVisRestrictionCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        let has_one_segment = psi_element_of::<RsPath>().with("hasOneSegment", |element| {
            element
                .as_node()
                .cloned()
                .and_then(RsPath::cast)
                .is_some_and(|path| {
                    path.path().is_none()
                        && path.type_qual().is_none()
                        && path.coloncolon().is_none()
                })
        });
        psi_element_of_kind(SyntaxKind::IDENTIFIER.raw())
            .with_parent(has_one_segment)
            .with_super_parent(2, psi_element_of::<RsVisRestriction>())
            .into()
    }
}
