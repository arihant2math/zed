//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/RsEnterInLineCommentHandler.kt

use rover_base::text::TextSize;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::doc_syntax::RsDocKind;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::SyntaxElement;
use rover_syntax::token_type::RS_DOC_COMMENTS;

use crate::framework::action::find_element_at;
use crate::framework::editor::Editor;
use crate::typing::utils::EnterHandlerResult;

/// Continues a line comment or an end-of-line doc comment on the next line when Enter is
/// pressed inside it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsEnterInLineCommentHandler;

impl RsEnterInLineCommentHandler {
    /// Called before the line break is inserted at `caret_offset` of the document of `editor`.
    /// The handler may modify the document and move `caret_offset` (where the line break is
    /// inserted) and `caret_advance` (how far the caret moves after it).
    pub fn preprocess_enter(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        caret_offset: &mut TextSize,
        caret_advance: &mut TextSize,
    ) -> EnterHandlerResult {
        // return if this is not a Rust file
        let file_id = editor.file_id();
        if RsFile::from_file_id(db, file_id).is_none() {
            return EnterHandlerResult::Continue;
        }

        // commit any changes, so we'll get latest syntax tree
        if let Err(error) = editor.commit(db) {
            tracing::error!("cannot commit the document: {error}");
            return EnterHandlerResult::Continue;
        }
        let Some(root) = db.rust_syntax(file_id) else {
            return EnterHandlerResult::Continue;
        };

        let caret = *caret_offset;
        let text = editor.text();

        // skip following spaces and tabs
        let offset = shift_forward(text, caret, b" \t");

        // figure out if the caret is at the end of the line
        let is_eol = text.as_bytes().get(usize::from(offset)) == Some(&b'\n');

        // find the element at the caret
        let Some(token) = find_element_at(&root, offset) else {
            return EnterHandlerResult::Continue;
        };
        let mut element_at_caret = SyntaxElement::Token(token);
        if is_eol && is_eol_whitespace(&element_at_caret, offset) {
            // ... or the previous one if this is end-of-line whitespace
            let Some(prev) = prev_sibling(&element_at_caret) else {
                return EnterHandlerResult::Continue;
            };
            element_at_caret = prev;
        }

        let (kind, start) = containing_doc(&element_at_caret).unwrap_or_else(|| {
            (
                element_at_caret.kind(),
                element_at_caret.text_range().start(),
            )
        });

        // check if the element at the caret is a line comment
        // and extract the comment token (//, /// or //!) from the comment text
        let prefix = match SyntaxKind::from_raw(kind) {
            Some(SyntaxKind::OUTER_EOL_DOC_COMMENT) => RsDocKind::OuterEol.prefix(),
            Some(SyntaxKind::INNER_EOL_DOC_COMMENT) => RsDocKind::InnerEol.prefix(),
            Some(SyntaxKind::EOL_COMMENT) => {
                // return if caret is at end of line for a non-documentation comment
                if is_eol {
                    return EnterHandlerResult::Continue;
                }
                "//"
            }
            _ => return EnterHandlerResult::Continue,
        };
        let prefix_len = TextSize::of(prefix);

        // If caret is currently inside some prefix, do nothing.
        if offset < start + prefix_len {
            return EnterHandlerResult::Continue;
        }

        if text[usize::from(offset)..].starts_with(prefix) {
            // If caret is currently at the beginning of some sequence which
            // starts the same as our prefix, we are at one of these situations:
            // a)  // comment
            //     <caret>// comment
            // b) // comment <caret>//comment
            // Here, we don't want to insert any prefixes, as there is already one
            // in code. We only have to insert space after prefix if it's missing
            // and update caret position.
            let after_prefix = offset + prefix_len;
            let needs_space = text
                .as_bytes()
                .get(usize::from(after_prefix))
                .is_some_and(|&b| b != b' ');
            if needs_space && let Err(error) = editor.insert_string(after_prefix, " ") {
                tracing::error!("cannot insert a space after the comment prefix: {error}");
                return EnterHandlerResult::Continue;
            }
            *caret_offset = offset;
        } else {
            // Otherwise; add one space, if caret isn't at one
            // currently, and insert prefix just before it.
            let prefix_to_add = if text.as_bytes().get(usize::from(caret)) != Some(&b' ') {
                format!("{prefix} ")
            } else {
                prefix.to_owned()
            };
            if let Err(error) = editor.insert_string(caret, &prefix_to_add) {
                tracing::error!("cannot insert the comment prefix: {error}");
                return EnterHandlerResult::Continue;
            }
            *caret_advance = TextSize::of(&prefix_to_add);
        }

        EnterHandlerResult::Default
    }
}

/// Whether `element` is whitespace at the end of a line containing `caret_offset`:
///
/// ```text
/// fooo  <caret>
///
///
/// ```
///
/// but not
///
/// ```text
/// fooo
///
/// <caret>
/// ```
fn is_eol_whitespace(element: &SyntaxElement, caret_offset: TextSize) -> bool {
    if element.kind() != SyntaxKind::WHITE_SPACE.raw() {
        return false;
    }
    match element.text().find('\n') {
        None => true,
        Some(pos) => caret_offset <= element.text_range().start() + TextSize::new(pos as u32),
    }
}

/// The index of the first byte of `text` at or after `offset` that is not one of `skipped`.
fn shift_forward(text: &str, offset: TextSize, skipped: &[u8]) -> TextSize {
    let start = usize::from(offset);
    let len = text.as_bytes()[start.min(text.len())..]
        .iter()
        .take_while(|byte| skipped.contains(byte))
        .count();
    TextSize::try_from(start + len).expect("invariant: the offset is within the text")
}

fn prev_sibling(element: &SyntaxElement) -> Option<SyntaxElement> {
    match element {
        SyntaxElement::Node(node) => node.prev_sibling_or_token(),
        SyntaxElement::Token(token) => token.prev_sibling_or_token(),
    }
}

/// The kind and start offset of the doc comment `element` belongs to.
fn containing_doc(element: &SyntaxElement) -> Option<(RawSyntaxKind, TextSize)> {
    if RS_DOC_COMMENTS.contains(element.kind()) {
        return Some((element.kind(), element.text_range().start()));
    }
    element
        .parent()?
        .ancestors()
        .find(|node| RS_DOC_COMMENTS.contains(node.kind()))
        .map(|node| (node.kind(), node.text_range().start()))
}
