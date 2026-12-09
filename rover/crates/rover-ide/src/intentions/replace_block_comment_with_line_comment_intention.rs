//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ReplaceBlockCommentWithLineCommentIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::psi_modification_util::PsiModificationUtil;

/// Replaces a `/* */` comment with one `//` comment per line.
#[derive(Debug, Clone, Copy, Default)]
pub struct ReplaceBlockCommentWithLineCommentIntention;

impl ReplaceBlockCommentWithLineCommentIntention {
    /// The length of `/*` or `*/`.
    pub const BLOCK_COMMENT_DELIMITER_LEN: usize = 2;
}

impl RsElementBaseIntentionAction for ReplaceBlockCommentWithLineCommentIntention {
    type Ctx = SyntaxToken;

    fn text(&self) -> String {
        self.family_name()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.replace.with.end.line.comment", &[])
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
        (element.kind() == SyntaxKind::BLOCK_COMMENT.raw()
            && PsiModificationUtil::can_replace(db, &SyntaxElement::from(element.clone())))
        .then(|| element.clone())
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: SyntaxToken) {
        let block_comment = applicable;
        let Some(parent) = block_comment.parent() else {
            return;
        };
        let factory = RsPsiFactory::new();

        let space = match block_comment.prev_sibling_or_token() {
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
        let indent = format!("\n{space}");

        let mut elements = Vec::new();
        for (index, line) in lines(content(&block_comment)).into_iter().enumerate() {
            if index > 0 {
                elements.push(factory.create_whitespace(&indent).into());
            }
            elements.push(
                factory
                    .create_line_comment(&format!(" {}", line.trim()))
                    .into(),
            );
        }

        let range = block_comment.text_range();
        let caret = ctx.editor().map(|editor| editor.caret_offset());
        let mut editor = SyntaxEditor::new(parent);
        editor.replace_with_many(block_comment, elements);
        if let Err(error) = ctx.add_syntax_edit(editor).and_then(|()| ctx.commit()) {
            tracing::error!("cannot replace the block comment: {error}");
            return;
        }
        if let (Some(caret), Some(editor)) = (caret, ctx.editor())
            && range.contains(caret)
        {
            editor.move_caret_to_offset(range.start());
        }
    }
}

/// Splits `text` at line breaks the way Kotlin's `String.lines` does.
fn lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut rest = text;
    while let Some(index) = rest.find(['\n', '\r']) {
        lines.push(&rest[..index]);
        let separator_len = if rest[index..].starts_with("\r\n") {
            2
        } else {
            1
        };
        rest = &rest[index + separator_len..];
    }
    lines.push(rest);
    lines
}

/// The text of a block comment without its delimiters, trimmed.
fn content(block_comment: &SyntaxToken) -> &str {
    const LEN: usize = ReplaceBlockCommentWithLineCommentIntention::BLOCK_COMMENT_DELIMITER_LEN;
    let text = block_comment.text();
    let start = text
        .char_indices()
        .nth(LEN)
        .map_or(text.len(), |(index, _)| index);
    let end = text
        .char_indices()
        .rev()
        .nth(LEN - 1)
        .map_or(0, |(index, _)| index);
    text.get(start..end).unwrap_or_default().trim()
}

#[cfg(test)]
mod tests {
    use rover_base::text::TextSize;
    use rover_base::vfs::VfsPath;
    use rover_db::Change;
    use rover_syntax::generated::SyntaxKind;

    use super::*;

    fn replace(text: &str, caret: u32) -> (String, TextSize) {
        let db = RoverDb::new();
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let root = db.rust_syntax(file_id).unwrap();
        let comment = root
            .descendants_with_tokens()
            .filter_map(SyntaxElement::into_token)
            .find(|token| token.kind() == SyntaxKind::BLOCK_COMMENT.raw())
            .unwrap();
        let mut editor = Editor::for_file(&db, file_id).unwrap();
        editor.move_caret_to_offset(TextSize::new(caret));
        let mut ctx = ActionContext::new(&db).with_editor(&mut editor);
        RsElementBaseIntentionAction::invoke(
            &ReplaceBlockCommentWithLineCommentIntention,
            &mut ctx,
            comment,
        );
        (editor.text().to_string(), editor.caret_offset())
    }

    #[test]
    fn converts_a_single_line_comment() {
        let (text, caret) = replace("/* Hello, World! */", 5);
        assert_eq!(text, "// Hello, World!");
        assert_eq!(caret, TextSize::new(0));
    }

    #[test]
    fn keeps_the_indent_of_every_line() {
        let (text, _) = replace(
            "fn foo() {\n    /*\n    First\n\n    Second Third\n    */\n    let x = 1;\n}",
            0,
        );
        assert_eq!(
            text,
            "fn foo() {\n    // First\n    // \n    // Second Third\n    let x = 1;\n}"
        );
    }

    #[test]
    fn lines_split_like_kotlin() {
        assert_eq!(lines("a\r\nb\rc\n"), ["a", "b", "c", ""]);
    }
}
