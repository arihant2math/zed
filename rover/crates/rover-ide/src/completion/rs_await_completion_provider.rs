//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsAwaitCompletionProvider.kt

use rover_base::user_data::Key;
use rover_core::lang_core::DbPsiPattern;
use rover_core::presentation::TypeRenderingExt;
use rover_core::psi::completion_utils::safe_get_original_or_self;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{RsElementPsiElementExt, RsMethodOrFieldExt};
use rover_core::resolve::ImplLookup;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsFieldLookup;
use rover_syntax::pattern::{ProcessingContext, psi_element_of, psi_element_of_kind};

use crate::completion::lookup_elements::LookupElementsLookupElementExt;
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::completion::rs_lookup_element::KeywordKind;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, LookupElement,
};

/// Completes the postfix `.await` on futures (since edition 2018).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsAwaitCompletionProvider;

/// The output type of the awaited future, saved by the pattern.
static AWAIT_TY: Key<Ty> = Key::new("AWAIT_TY");

impl CompletionProvider for RsAwaitCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        _parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let Some(await_ty) = context.get(&AWAIT_TY) else {
            return;
        };
        let type_text = await_ty.render(
            db,
            None,
            usize::MAX,
            "<unknown>",
            "<anonymous>",
            "'<unknown>",
            "<unknown>",
            "{integer}",
            "{float}",
            &Default::default(),
            true,
            false,
            false,
            false,
        );
        let item = LookupElement::create("await")
            .bold()
            .with_type_text(type_text);
        result.add_element(item.to_keyword_element(KeywordKind::Await));
    }
}

impl RsCompletionProvider for RsAwaitCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        DbPsiPattern::new(
            psi_element_of_kind(SyntaxKind::IDENTIFIER.raw())
                .with_parent(psi_element_of::<RsFieldLookup>()),
            "RsPostfixAwait",
            |db, element, context| {
                let Some(field_lookup) = element
                    .parent()
                    .and_then(|parent| PsiNode::new(RsNode::from(parent)).cast::<RsFieldLookup>())
                else {
                    return false;
                };
                if !field_lookup.is_at_least_edition_2018(db) {
                    return false;
                }
                let receiver = safe_get_original_or_self(db, &field_lookup.receiver(db));
                let lookup = ImplLookup::relative_to(db, &receiver);
                let await_ty = lookup
                    .lookup_future_output_ty(&receiver.type_(db), true)
                    .value;
                if await_ty.is_unknown() {
                    return false;
                }
                context.put(&AWAIT_TY, await_ty);
                true
            },
        )
    }
}
