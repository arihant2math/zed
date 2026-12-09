//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ReplaceLineCommentWithBlockCommentIntention.kt

use std::iter;

use rover_base::bundle::RsBundle;
use rover_core::psi::ext::PsiElementSyntaxElementExt;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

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
        let Some(parent) = first_line_comment.parent() else {
            return;
        };
        let indent = match first_line_comment.prev_sibling_or_token() {
            Some(SyntaxElement::Token(whitespace))
                if whitespace.kind() == SyntaxKind::WHITE_SPACE.raw() =>
            {
                whitespace
                    .text()
                    .rsplit('\n')
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            }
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

        let mut editor = SyntaxEditor::new(parent);
        for line_comment in line_comments.iter().skip(1) {
            if let Some(SyntaxElement::Token(whitespace)) = line_comment.prev_sibling_or_token()
                && whitespace.kind() == SyntaxKind::WHITE_SPACE.raw()
            {
                editor.delete(whitespace);
            }
            editor.delete(line_comment.clone());
        }
        let new_block_comment = RsPsiFactory::new().create_block_comment(&block_comment_text);
        editor.replace(first_line_comment, new_block_comment);
        if let Err(error) = ctx.add_syntax_edit(editor).and_then(|()| ctx.commit()) {
            tracing::error!("cannot replace the line comments: {error}");
        }
    }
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
