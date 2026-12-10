//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ReplaceLineCommentWithBlockCommentIntention.kt

use std::iter;

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::ext::PsiElementSyntaxElementExt;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_db::edit::PsiTransactionError;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::{Indel, TextEdit};

use crate::fixes::add_remaining_arms_fix::reformat_ranges;
use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::psi_modification_util::PsiModificationUtil;

/// Replaces a run of successive `//` comments with one `/* */` comment.
#[derive(Debug, Clone, Copy, Default)]
pub struct ReplaceLineCommentWithBlockCommentIntention;

impl ReplaceLineCommentWithBlockCommentIntention {
    /// The length of `//`.
    pub const LINE_COMMENT_PREFIX_LEN: usize = 2;
}

impl RsElementBaseIntentionAction for ReplaceLineCommentWithBlockCommentIntention {
    /// The first comment of the run.
    type Ctx = SyntaxToken;

    fn text(&self) -> String {
        self.family_name()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.replace.with.block.comment", &[])
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn function_like_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<SyntaxToken> {
        if element.kind() != SyntaxKind::EOL_COMMENT.raw() {
            return None;
        }
        let first = iter::successors(Some(element.clone()), prev_comment).last()?;
        PsiModificationUtil::can_replace(db, &SyntaxElement::from(first.clone())).then_some(first)
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: SyntaxToken) {
        let first_line_comment = applicable;
        let indent = match first_line_comment.prev_sibling_or_token() {
            Some(SyntaxElement::Token(whitespace)) if is_whitespace(&whitespace) => whitespace
                .text()
                .rsplit('\n')
                .next()
                .unwrap_or_default()
                .to_owned(),
            _ => String::new(),
        };

        let line_comments: Vec<SyntaxToken> =
            iter::successors(Some(first_line_comment.clone()), next_comment).collect();

        let block_comment_text = if let [single] = line_comments.as_slice() {
            format!(" {} ", content(single))
        } else {
            let lines: Vec<String> = line_comments
                .iter()
                .map(|comment| format!("{indent}{}", content(comment)))
                .collect();
            format!("\n{}\n{indent}", lines.join("\n"))
        };
        let new_block_comment = RsPsiFactory::new().create_block_comment(&block_comment_text);

        let result = match first_line_comment.file_id() {
            Some(file_id) => replace_in_file(ctx, file_id, &line_comments, &new_block_comment),
            None => replace_in_tree(ctx, &line_comments, new_block_comment),
        };
        if let Err(error) = result {
            tracing::error!("cannot replace the line comments: {error}");
        }
    }
}

/// Replaces `line_comments` with `block_comment` one PSI modification at a time, each changing
/// the document the way IntelliJ's `CodeEditUtil` does: deleting a whitespace puts a line break
/// back after the first comment, and the whitespaces brought together by deleting a comment are
/// merged. Then the whitespace around the block comment is reformatted, as the postponed
/// formatting of the generated nodes does.
fn replace_in_file(
    ctx: &mut ActionContext<'_>,
    file_id: FileId,
    line_comments: &[SyntaxToken],
    block_comment: &SyntaxToken,
) -> Result<(), PsiTransactionError> {
    let [first_line_comment, rest @ ..] = line_comments else {
        return Ok(());
    };
    let first_range = first_line_comment.text_range();
    let after_first = first_range.end();
    let newline = TextSize::of("\n");

    let mut changes = Vec::new();
    // The whitespace between the first comment and the next remaining one.
    let mut between = rest
        .first()
        .and_then(|it| it.prev_sibling_or_token()?.into_token())
        .filter(is_whitespace)
        .map(|it| it.text().to_owned())
        .unwrap_or_default();
    for line_comment in rest {
        if !between.is_empty() {
            changes.push(Indel::delete(TextRange::at(
                after_first,
                TextSize::of(&*between),
            )));
        }
        changes.push(Indel::insert(after_first, "\n"));
        changes.push(Indel::delete(TextRange::at(
            after_first + newline,
            line_comment.text_range().len(),
        )));
        between = "\n".to_owned();
        let Some(right) = line_comment.next_token() else {
            continue;
        };
        if line_comment.next_sibling_or_token().is_none() {
            changes.push(Indel::delete(TextRange::at(after_first, newline)));
            changes.push(Indel::insert(after_first, "\n"));
            if is_whitespace(&right) {
                between.push_str(right.text());
            }
        } else if is_whitespace(&right) {
            if blank_lines(&between) < blank_lines(right.text()) {
                changes.push(Indel::delete(TextRange::at(after_first, newline)));
                between = right.text().to_owned();
            } else {
                changes.push(Indel::delete(TextRange::at(
                    after_first + newline,
                    right.text_range().len(),
                )));
            }
        }
    }
    changes.push(Indel::replace(first_range, block_comment.text()));

    for change in changes {
        ctx.transaction
            .add_file_edit(file_id, TextEdit::from_indels(vec![change])?)?;
        ctx.commit()?;
    }

    let block_comment_range = TextRange::at(first_range.start(), block_comment.text_range().len());
    let mut generated_whitespaces = vec![
        first_line_comment
            .prev_token()
            .filter(is_whitespace)
            .map_or(TextRange::empty(first_range.start()), |it| it.text_range()),
    ];
    if !rest.is_empty() {
        generated_whitespaces.push(TextRange::at(
            block_comment_range.end(),
            TextSize::of(&*between),
        ));
    }
    reformat_ranges(ctx, file_id, &generated_whitespaces)
}

/// Replaces `line_comments` with `block_comment` in one edit of a tree that is not a file, such as
/// an injected one.
fn replace_in_tree(
    ctx: &mut ActionContext<'_>,
    line_comments: &[SyntaxToken],
    block_comment: SyntaxToken,
) -> Result<(), PsiTransactionError> {
    let [first_line_comment, rest @ ..] = line_comments else {
        return Ok(());
    };
    let Some(parent) = first_line_comment.parent() else {
        return Ok(());
    };
    let mut editor = SyntaxEditor::new(parent);
    for line_comment in rest {
        if let Some(SyntaxElement::Token(whitespace)) = line_comment.prev_sibling_or_token()
            && is_whitespace(&whitespace)
        {
            editor.delete(whitespace);
        }
        editor.delete(line_comment.clone());
    }
    editor.replace(first_line_comment.clone(), block_comment);
    ctx.add_syntax_edit(editor)?;
    ctx.commit()
}

fn is_whitespace(token: &SyntaxToken) -> bool {
    token.kind() == SyntaxKind::WHITE_SPACE.raw()
}

fn blank_lines(whitespace: &str) -> usize {
    whitespace.matches('\n').count()
}

/// The text of a line comment without `//`, trimmed, with `/*` and `*/` broken up so that they
/// can't end the block comment.
fn content(line_comment: &SyntaxToken) -> String {
    line_comment
        .text()
        .chars()
        .skip(ReplaceLineCommentWithBlockCommentIntention::LINE_COMMENT_PREFIX_LEN)
        .collect::<String>()
        .replace("/*", "/ *")
        .replace("*/", "* /")
        .trim()
        .to_owned()
}

/// The line comment before `comment`, separated from it by whitespace only.
fn prev_comment(comment: &SyntaxToken) -> Option<SyntaxToken> {
    SyntaxElement::from(comment.clone())
        .get_prev_non_whitespace_sibling()?
        .into_token()
        .filter(|it| it.kind() == SyntaxKind::EOL_COMMENT.raw())
}

/// The line comment after `comment`, separated from it by whitespace only.
fn next_comment(comment: &SyntaxToken) -> Option<SyntaxToken> {
    SyntaxElement::from(comment.clone())
        .get_next_non_whitespace_sibling()?
        .into_token()
        .filter(|it| it.kind() == SyntaxKind::EOL_COMMENT.raw())
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::VfsPath;
    use rover_db::Change;

    use super::*;

    fn replace(text: &str) -> String {
        let db = RoverDb::new();
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let root = db.rust_syntax(file_id).unwrap();
        let comment = root
            .descendants_with_tokens()
            .filter_map(SyntaxElement::into_token)
            .find(|token| token.kind() == SyntaxKind::EOL_COMMENT.raw())
            .unwrap();
        let mut editor = Editor::for_file(&db, file_id).unwrap();
        let mut ctx = ActionContext::new(&db).with_editor(&mut editor);
        RsElementBaseIntentionAction::invoke(
            &ReplaceLineCommentWithBlockCommentIntention,
            &mut ctx,
            comment,
        );
        editor.text().to_string()
    }

    #[test]
    fn converts_a_single_line_comment() {
        assert_eq!(replace("// Hello, World!"), "/* Hello, World! */");
    }

    #[test]
    fn joins_successive_comments() {
        assert_eq!(
            replace("fn foo() {\n    // First\n\n    // Second\n    let x = 1;\n}"),
            "fn foo() {\n    /*\n    First\n    Second\n    */\n    let x = 1;\n}"
        );
    }

    #[test]
    fn breaks_up_nested_delimiters() {
        assert_eq!(replace("// a /* b */ c"), "/* a / * b * / c */");
    }
}
