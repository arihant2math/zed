//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RsJoinRawLinesHandler.kt

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{RsBlockExprExt, RsBlockExt};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsBlock, RsBlockExpr};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::SyntaxToken;
use rover_syntax::token_type::{RS_COMMENTS, RS_DOC_COMMENTS};

use crate::framework::action::find_element_at;
use crate::framework::editor::Editor;

/// Joins lines on "Join Lines" **before** the platform joins them: unwraps a block whose only
/// content is a tail expression and joins the lines of an end-of-line doc comment.
///
/// See [`RsJoinLinesHandler`](crate::actions::RsJoinLinesHandler).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsJoinRawLinesHandler;

impl RsJoinRawLinesHandler {
    /// Tries to join the lines of the unmodified document of `editor`, whose file is committed
    /// to `db`. `start` is the offset right after the last non-space char of the first line,
    /// `end` the offset of the first non-space char of the next line. Returns the offset to place
    /// the caret at, or `None` if this handler can't join the lines.
    pub fn try_join_raw_lines(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        start: TextSize,
        end: TextSize,
    ) -> Option<TextSize> {
        let file = RsFile::from_file_id(db, editor.file_id())?;
        if start == TextSize::ZERO {
            return None;
        }

        if let Some(caret) = try_join_single_expression_block(db, editor, &file, start) {
            return Some(caret);
        }

        let root = file.syntax_node(db).syntax().clone();
        let left_psi = containing_doc(&find_element_at(&root, start)?)?;
        let right_psi = containing_doc(&find_element_at(&root, end)?)?;

        if left_psi != right_psi {
            return None;
        }

        match SyntaxKind::from_raw(left_psi.1)? {
            SyntaxKind::INNER_EOL_DOC_COMMENT | SyntaxKind::OUTER_EOL_DOC_COMMENT => {
                join_line_doc_comment(editor, start, end)
            }
            _ => None,
        }
    }

    /// This handler joins raw lines only.
    pub fn try_join_lines(
        &self,
        _db: &RoverDb,
        _editor: &mut Editor,
        _start: TextSize,
        _end: TextSize,
    ) -> Option<TextSize> {
        None
    }
}

/// Joins the lines of an end-of-line doc comment, removing the `///` or `//!` prefix of the
/// second line. Normally this is handled by the commenter, but Rust has different styles of
/// documentation comments.
fn join_line_doc_comment(editor: &mut Editor, start: TextSize, end: TextSize) -> Option<TextSize> {
    let prefix_end = end + TextSize::new(3);
    let prefix = editor
        .text()
        .get(usize::from(end)..usize::from(prefix_end))?;
    if prefix != "///" && prefix != "//!" {
        return None;
    }
    let range = TextRange::new(start, prefix_end);
    if let Err(error) = editor.delete_string(range) {
        tracing::error!("failed to join a doc comment: {error}");
        return None;
    }
    Some(start)
}

fn try_join_single_expression_block(
    db: &RoverDb,
    editor: &mut Editor,
    file: &RsFile,
    start: TextSize,
) -> Option<TextSize> {
    let root = file.syntax_node(db).syntax().clone();
    let lbrace = find_element_at(&root, start - TextSize::new(1))?;
    if lbrace.kind() != SyntaxKind::LBRACE.raw() {
        return None;
    }

    let block = PsiNode::new(RsBlock::cast(lbrace.parent()?)?);

    let tail_stmt = block.single_tail_stmt(db)?;
    let block_syntax = block.syntax_node(db);
    if block_syntax
        .syntax()
        .children_with_tokens()
        .any(|it| RS_COMMENTS.contains(it.kind()))
    {
        return None;
    }
    let tail_expr = tail_stmt.syntax_node(db).expr()?.syntax().text();

    let parent = block_syntax.syntax().parent()?;
    if let Some(block_expr) = RsBlockExpr::cast(parent.clone()) {
        let block_expr = PsiNode::new(block_expr);
        if block_expr.is_unsafe(db)
            || block_expr.is_async(db)
            || block_expr.is_try(db)
            || block_expr.is_const(db)
        {
            return None;
        }
        let range = parent.text_range();
        if let Some(arm) = parent
            .parent()
            .filter(|it| it.kind() == SyntaxKind::MATCH_ARM.raw())
            && arm
                .last_child_or_token()
                .is_none_or(|it| it.kind() != SyntaxKind::COMMA.raw())
        {
            editor.insert_string(arm.text_range().end(), ",").ok()?;
        }
        editor.replace_string(range, &tail_expr).ok()?;
        return Some(range.start());
    }

    if matches!(
        SyntaxKind::from_raw(parent.kind()),
        Some(SyntaxKind::IF_EXPR | SyntaxKind::ELSE_BRANCH)
    ) {
        let range = block_syntax.syntax().text_range();
        editor
            .replace_string(range, &format!("{{ {tail_expr} }}"))
            .ok()?;
        return Some(range.start());
    }

    None
}

/// The doc comment `token` belongs to: its kind and range.
fn containing_doc(token: &SyntaxToken) -> Option<(TextRange, RawSyntaxKind)> {
    if RS_DOC_COMMENTS.contains(token.kind()) {
        return Some((token.text_range(), token.kind()));
    }
    token
        .parent_ancestors()
        .find(|it| RS_DOC_COMMENTS.contains(it.kind()))
        .map(|it| (it.text_range(), it.kind()))
}
