//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/RsEnterInStringLiteralHandler.kt

use rover_base::text::TextSize;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::token_type::{RS_RAW_LITERALS, RS_STRING_LITERALS};

use crate::framework::editor::Editor;
use crate::typing::rs_quote_handler::RsQuoteHandler;
use crate::typing::utils::{
    EnterHandlerResult, HighlighterIterator, STRING_LITERAL_ESCAPES, is_valid_inner_offset,
};

/// Continues a single-line string literal on the next line with a trailing `\` when Enter is
/// pressed inside it, and keeps the contents of raw literals unindented.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsEnterInStringLiteralHandler;

impl RsEnterInStringLiteralHandler {
    /// Called before the line break is inserted at `caret_offset` of the document of `editor`.
    /// The handler may modify the document and move `caret_offset` (where the line break is
    /// inserted) and `caret_advance` (how far the caret moves after it).
    pub fn preprocess_enter(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        caret_offset: &mut TextSize,
        _caret_advance: &mut TextSize,
    ) -> EnterHandlerResult {
        if RsFile::from_file_id(db, editor.file_id()).is_none() {
            return EnterHandlerResult::Continue;
        }

        let offset = *caret_offset;
        if !is_valid_inner_offset(i64::from(offset.raw()), editor.text()) {
            return EnterHandlerResult::Continue;
        }

        let mut iterator = HighlighterIterator::new(editor.text(), offset);

        // Return if we are not inside literal contents (i.e. in prefix, suffix or delimiters)
        if !RsQuoteHandler.is_deep_inside_literal(&mut iterator, offset) {
            return EnterHandlerResult::Continue;
        }

        // Return if we are inside escape sequence
        if iterator
            .token_type()
            .is_some_and(|token_type| STRING_LITERAL_ESCAPES.contains(&token_type))
        {
            // If we are just at the beginning, we don't want to return, but
            // we have to determine literal type. Retreating iterator will do.
            if offset == iterator.start() {
                iterator.retreat();
            } else {
                return EnterHandlerResult::Continue;
            }
        }

        let Some(kind) = iterator.syntax_kind() else {
            return EnterHandlerResult::Continue;
        };
        if RS_STRING_LITERALS.contains(kind.raw()) {
            // In Rust, an unescaped newline inside a string literal is perfectly valid,
            // and can be used to format multiline text. So if there is at least one such
            // newline, don't try to be smart.
            let token_text = &editor.text()[iterator.range()];
            if has_unescaped_newline(token_text) {
                return EnterHandlerResult::Continue;
            }

            if let Err(error) = editor.insert_string(offset, "\\") {
                tracing::error!("cannot insert a line continuation: {error}");
                return EnterHandlerResult::Continue;
            }
            *caret_offset = offset + TextSize::new(1);
            EnterHandlerResult::DefaultForceIndent
        } else if RS_RAW_LITERALS.contains(kind.raw()) {
            EnterHandlerResult::DefaultSkipIndent
        } else {
            EnterHandlerResult::Continue
        }
    }
}

/// Whether `text` contains a line break that doesn't follow a backslash.
fn has_unescaped_newline(text: &str) -> bool {
    text.as_bytes()
        .windows(2)
        .any(|pair| pair[0] != b'\\' && pair[1] == b'\n')
}
