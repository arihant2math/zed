//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddMainFnFix.kt

use rover_base::bundle::RsBundle;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::rs_file::RsFile;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsBlock, RsFunction};
use rover_syntax::text_edit::TextEdit;

use crate::framework::action::{ActionContext, LocalQuickFix};

const MAIN_FN: &str = "fn main() {}";

/// Adds `fn main() { }` to the end of a file and puts the caret into its body.
#[derive(Debug, Clone)]
pub struct AddMainFnFix {
    file: RsFile,
}

impl AddMainFnFix {
    pub fn new(file: RsFile) -> AddMainFnFix {
        AddMainFnFix { file }
    }
}

impl LocalQuickFix for AddMainFnFix {
    fn name(&self) -> String {
        self.family_name()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.add.fn.main", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        let db = ctx.db;
        let Some(file_id) = self.file.file_id() else {
            return;
        };
        let Some(text) = db.file_text(file_id) else {
            return;
        };
        let edit = append_main_fn(&text);
        if let Err(error) = ctx
            .transaction
            .add_file_edit(file_id, edit)
            .map_err(Into::into)
            .and_then(|()| ctx.commit())
        {
            tracing::error!("cannot add `fn main`: {error}");
            return;
        }

        let Some(root) = db.rust_syntax(file_id) else {
            return;
        };
        let Some(lbrace) = root
            .children()
            .filter_map(RsFunction::cast)
            .last()
            .and_then(|function| function.syntax().children().find_map(RsBlock::cast))
            .and_then(|block| block.lbrace())
        else {
            return;
        };
        let offset = lbrace.text_range().start();
        if let Some(editor) = ctx.editor()
            && editor.file_id() == file_id
        {
            editor.move_caret_to_offset(offset + TextSize::new(1));
        }
    }
}

/// Appends `fn main() {}` to `text`, separated from the preceding items by a blank line and
/// replacing the whitespace at the end of the file.
fn append_main_fn(text: &str) -> TextEdit {
    let content = text.trim_end();
    let range = TextRange::new(TextSize::of(content), TextSize::of(text));
    let separator = if content.is_empty() { "" } else { "\n\n" };
    TextEdit::replace(range, format!("{separator}{MAIN_FN}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_fn_replaces_trailing_whitespace() {
        assert_eq!(append_main_fn("  \n").apply("  \n"), "fn main() {}");
        assert_eq!(
            append_main_fn("fn foo() {}\n").apply("fn foo() {}\n"),
            "fn foo() {}\n\nfn main() {}"
        );
        assert_eq!(append_main_fn("").apply(""), "fn main() {}");
    }
}
