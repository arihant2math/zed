//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/wordSelection/RsListSelectionHandler.kt

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsTypeArgumentList, RsTypeParameterList, RsValueArgumentList, RsValueParameterList,
};
use rover_syntax::red::SyntaxElement;
use rover_syntax::token_type::{RS_LIST_CLOSE_SYMBOLS, RS_LIST_OPEN_SYMBOLS};

use crate::word_selection::ExtendWordSelectionHandler;

pub struct RsListSelectionHandler;

impl ExtendWordSelectionHandler for RsListSelectionHandler {
    fn can_select(&self, e: &SyntaxElement) -> bool {
        let kind = e.kind();
        RsTypeArgumentList::can_cast(kind)
            || RsValueArgumentList::can_cast(kind)
            || RsTypeParameterList::can_cast(kind)
            || RsValueParameterList::can_cast(kind)
    }

    fn select(
        &self,
        db: &RoverDb,
        e: &SyntaxElement,
        editor_text: &str,
        cursor_offset: TextSize,
    ) -> Option<Vec<TextRange>> {
        let _ = (db, editor_text, cursor_offset);
        let node = e.as_node()?;
        let start_node = node
            .children_with_tokens()
            .find(|child| RS_LIST_OPEN_SYMBOLS.contains(child.kind()))?;
        let end_node = node
            .children_with_tokens()
            .find(|child| RS_LIST_CLOSE_SYMBOLS.contains(child.kind()))?;
        let range = TextRange::try_new(
            start_node.text_range().start() + TextSize::from(1),
            end_node.text_range().start(),
        )?;
        Some(vec![range])
    }
}
