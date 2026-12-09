//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ReplaceLineCommentWithBlockCommentIntention.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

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
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<SyntaxToken> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: SyntaxToken) {
        todo!()
    }
}

/// The text of a line comment without `//`, trimmed, with `/*` and `*/` broken up so that they
/// can't end the block comment.
fn content(line_comment: &SyntaxToken) -> String {
    todo!()
}

/// The line comment before `comment`, separated from it by whitespace only.
fn prev_comment(comment: &SyntaxToken) -> Option<SyntaxToken> {
    todo!()
}

/// The line comment after `comment`, separated from it by whitespace only.
fn next_comment(comment: &SyntaxToken) -> Option<SyntaxToken> {
    todo!()
}
