//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ReplaceBlockCommentWithLineCommentIntention.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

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
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<SyntaxToken> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: SyntaxToken) {
        todo!()
    }
}

/// The text of a block comment without its delimiters, trimmed.
fn content(block_comment: &SyntaxToken) -> &str {
    todo!()
}
