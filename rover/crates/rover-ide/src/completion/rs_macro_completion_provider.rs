//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsMacroCompletionProvider.kt

use rover_base::text::TextSize;
use rover_base::user_data::Key;
use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_core::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::rs_code_fragment::RsCodeFragment;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::pattern::{ProcessingContext, psi_element, psi_element_of_kind};
use rover_syntax::red::{Direction, SyntaxElement};
use rover_syntax::token_type::RS_COMMENTS;

use crate::completion::rs_completion_contributor::rerun_completion;
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, DUMMY_IDENTIFIER_TRIMMED,
};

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
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let position = &parameters.position;
        let Some(parent) = position.parent() else {
            return;
        };
        let Some(mod_) = PsiNode::new(RsNode::from(parent)).ancestor_or_self::<AnyRsMod>(db) else {
            return;
        };
        if let AnyRsMod::ModItem(mod_item) = &mod_
            && mod_item.syntax_node(db).identifier().as_ref() == Some(position)
        {
            return;
        }

        let mut left_siblings = position
            .siblings_with_tokens(Direction::Prev)
            .skip(1)
            .filter(|it| !is_whitespace_comment_or_error(it))
            .take_while(|it| {
                matches!(
                    SyntaxKind::from_raw(it.kind()),
                    Some(SyntaxKind::IDENTIFIER | SyntaxKind::COLONCOLON)
                )
            })
            .collect::<Vec<_>>();
        if left_siblings.len() > MAXIMUM_SUPPORTED_SEGMENTS * 2 {
            return;
        }
        left_siblings.reverse();
        let left_siblings_text: String = left_siblings.iter().map(SyntaxElement::text).collect();
        if left_siblings.is_empty() && position.text() == DUMMY_IDENTIFIER_TRIMMED {
            return;
        }

        // Convert to a macro call so that only macros are suggested
        let text = format!("{left_siblings_text}{}!()", position.text());
        let fragment = RsCodeFragment::new_expression(&text, AnyRsElement::from(mod_), None);
        fragment
            .root()
            .tree_root()
            .user_data()
            .put(&FORCE_OUT_OF_SCOPE_COMPLETION, true);

        let offset =
            TextSize::of(&left_siblings_text) + (parameters.offset - position.text_range().start());
        let Some(element) = fragment.root().token_at_offset(offset).right_biased() else {
            return;
        };
        let fragment_parameters = CompletionParameters {
            position: element,
            offset,
            ..parameters.clone()
        };
        rerun_completion(db, &fragment_parameters, result);
    }
}

impl RsCompletionProvider for RsMacroCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        let incomplete_item = psi_element()
            .with_element_type_in(AnyRsItemElement::KINDS)
            .with_last_child(RsPsiPattern::error());
        psi_element_of_kind(SyntaxKind::IDENTIFIER.raw())
            .and_not(
                psi_element()
                    .with_prev_sibling_skipping(RsPsiPattern::whitespace(), incomplete_item),
            )
            .with_parent(psi_element().with_element_type_in(AnyRsMod::KINDS))
            .into()
    }
}

fn is_whitespace_comment_or_error(element: &SyntaxElement) -> bool {
    let kind = element.kind();
    kind == SyntaxKind::WHITE_SPACE.raw()
        || kind == SyntaxKind::ERROR.raw()
        || RS_COMMENTS.contains(kind)
}

const MAXIMUM_SUPPORTED_SEGMENTS: usize = 10;

/// Set on the root of an expression code fragment to complete out-of-scope items in it, which
/// is otherwise not done in expression code fragments.
pub static FORCE_OUT_OF_SCOPE_COMPLETION: Key<bool> = Key::new("FORCE_OUT_OF_SCOPE_COMPLETION");
