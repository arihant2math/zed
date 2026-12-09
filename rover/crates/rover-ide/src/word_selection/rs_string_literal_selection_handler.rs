//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/wordSelection/RsStringLiteralSelectionHandler.kt

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::lexer::{ESCAPABLE_LITERALS_TOKEN_SET, RsEscapesLexer};
use rover_syntax::literal::{RsLiteralKind, RsLiteralKindKind};
use rover_syntax::red::SyntaxElement;
use rover_syntax::token_type::RS_ALL_STRING_LITERALS;

use crate::word_selection::{ExtendWordSelectionHandler, SelectWordUtil, default_select};

pub struct RsStringLiteralSelectionHandler;

impl ExtendWordSelectionHandler for RsStringLiteralSelectionHandler {
    fn can_select(&self, e: &SyntaxElement) -> bool {
        RS_ALL_STRING_LITERALS.contains(e.kind())
    }

    fn select(
        &self,
        db: &RoverDb,
        e: &SyntaxElement,
        editor_text: &str,
        cursor_offset: TextSize,
    ) -> Option<Vec<TextRange>> {
        let _ = db;
        let token = e.as_token()?;
        let kind = RsLiteralKind::from_syntax_token(token)?;
        if !matches!(kind.kind, RsLiteralKindKind::String { .. }) {
            return None;
        }
        let value_range = kind
            .offsets()?
            .value?
            .shift_right(token.text_range().start());
        let mut result = default_select(e, editor_text, cursor_offset).unwrap_or_default();

        if ESCAPABLE_LITERALS_TOKEN_SET.contains(e.kind())
            && let Some(lexer) = SyntaxKind::from_raw(e.kind()).and_then(RsEscapesLexer::of)
        {
            SelectWordUtil::add_word_honoring_escape_sequences(
                editor_text,
                value_range,
                cursor_offset,
                lexer,
                &mut result,
            );
        }

        result.push(value_range);
        Some(result)
    }
}
