//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/wordSelection/RsGroupSelectionHandler.kt

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind::{LBRACE, RBRACE, WHITE_SPACE};
use rover_syntax::generated::nodes::{RsMembers, RsStmt};
use rover_syntax::red::SyntaxElement;
use rover_syntax::token_type::RS_COMMENTS;

use crate::word_selection::{
    ExtendWordSelectionHandler, RsFieldLikeSelectionHandler, expand_to_whole_line,
};

pub struct RsGroupSelectionHandler;

impl ExtendWordSelectionHandler for RsGroupSelectionHandler {
    fn can_select(&self, e: &SyntaxElement) -> bool {
        RsStmt::can_cast(e.kind())
            || RsFieldLikeSelectionHandler::is_field_like_decl(e)
            || e.parent()
                .is_some_and(|parent| RsMembers::can_cast(parent.kind()))
            || RS_COMMENTS.contains(e.kind())
    }

    fn select(
        &self,
        db: &RoverDb,
        e: &SyntaxElement,
        editor_text: &str,
        cursor_offset: TextSize,
    ) -> Option<Vec<TextRange>> {
        // see com.intellij.codeInsight.editorActions.wordSelection.StatementGroupSelectioner for the reference implementation
        let _ = (db, cursor_offset);

        let mut start_element = e.clone();
        let mut end_element = e.clone();

        while let Some(sibling) = start_element.prev_sibling_or_token() {
            if sibling.kind() == LBRACE.raw() || is_separated_by_blank_line(&sibling) {
                break;
            }
            start_element = sibling;
        }

        while start_element.kind() == WHITE_SPACE.raw() {
            let Some(next) = start_element.next_sibling_or_token() else {
                break;
            };
            start_element = next;
        }

        while let Some(sibling) = end_element.next_sibling_or_token() {
            if sibling.kind() == RBRACE.raw() || is_separated_by_blank_line(&sibling) {
                break;
            }
            end_element = sibling;
        }

        while end_element.kind() == WHITE_SPACE.raw() {
            let Some(prev) = end_element.prev_sibling_or_token() else {
                break;
            };
            end_element = prev;
        }

        let range = TextRange::try_new(
            start_element.text_range().start(),
            end_element.text_range().end(),
        )?;
        Some(expand_to_whole_line(editor_text, Some(range)))
    }
}

fn is_separated_by_blank_line(sibling: &SyntaxElement) -> bool {
    sibling.kind() == WHITE_SPACE.raw() && line_count(&sibling.text()) > 2
}

/// The size of `LineTokenizer.tokenize(text, false)`.
fn line_count(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut count = 0;
    let mut line_start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' | b'\n' => {
                count += 1;
                if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
                    i += 1;
                }
                line_start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if line_start < bytes.len() {
        count += 1;
    }
    count
}

#[cfg(test)]
mod tests {
    use super::line_count;

    #[test]
    fn counts_lines_like_line_tokenizer() {
        assert_eq!(line_count(""), 0);
        assert_eq!(line_count(" "), 1);
        assert_eq!(line_count("\n"), 1);
        assert_eq!(line_count("\n    "), 2);
        assert_eq!(line_count("\n\n"), 2);
        assert_eq!(line_count("\r\n\r\n"), 2);
        assert_eq!(line_count("\n\n    "), 3);
        assert_eq!(line_count("\n\n\n"), 3);
    }
}
