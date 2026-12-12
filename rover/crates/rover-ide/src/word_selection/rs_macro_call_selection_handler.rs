//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/wordSelection/RsMacroCallSelectionHandler.kt

use rover_base::text::{TextRange, TextSize};
use rover_core::macros::{
    RsExpandedElementPsiElementExt, RsExpandedElementRsPossibleMacroCallExt,
    RsExpandedElementSyntaxTokenExt,
};
use rover_core::psi::attr_cache::AttrCache;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{AnyRsPossibleMacroCall, RsPossibleMacroCallExt};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsMacroArgument;
use rover_syntax::red::SyntaxElement;

use crate::word_selection::{ExtendWordSelectionHandler, SelectWordUtil};

/// Extends the selection inside a macro call body by the selection ranges of the elements the
/// body is expanded to.
pub struct RsMacroCallSelectionHandler;

impl ExtendWordSelectionHandler for RsMacroCallSelectionHandler {
    fn can_select(&self, e: &SyntaxElement) -> bool {
        e.parent().is_some_and(|parent| {
            parent
                .ancestors()
                .any(|ancestor| RsMacroArgument::can_cast(ancestor.kind()))
        })
    }

    fn select(
        &self,
        db: &RoverDb,
        e: &SyntaxElement,
        _editor_text: &str,
        cursor_offset: TextSize,
    ) -> Option<Vec<TextRange>> {
        let element_in_expansion = match e {
            SyntaxElement::Token(token) => token.find_expansion_elements(db, &AttrCache::NoCache),
            SyntaxElement::Node(node) => PsiNode::new(RsNode::from(node.clone()))
                .find_expansion_elements(db, &AttrCache::NoCache),
        }?
        .into_iter()
        .next()?;
        let offset_in_expansion = i64::from(u32::from(element_in_expansion.text_range().start()))
            + i64::from(u32::from(cursor_offset))
            - i64::from(u32::from(e.text_range().start()));
        let offset_in_expansion = TextSize::from(u32::try_from(offset_in_expansion).ok()?);
        let AnyRsPossibleMacroCall::MacroCall(call) =
            element_in_expansion.find_macro_call_expanded_from_non_recursive(db)?
        else {
            return None;
        };
        let call = AnyRsPossibleMacroCall::MacroCall(call);
        let expansion = call.expansion(db)?;
        let expansion_text = expansion.file.text(db);

        let mut ranges = Vec::new();
        SelectWordUtil::process_ranges(
            db,
            &SyntaxElement::Token(element_in_expansion),
            &expansion_text,
            offset_in_expansion,
            &mut |range| {
                ranges.push(range);
                false
            },
        );
        Some(
            ranges
                .into_iter()
                .filter_map(|range| call.map_range_from_expansion_to_call_body_strict(db, range))
                .collect(),
        )
    }
}
