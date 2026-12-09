//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ShareInPlaygroundIntention.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::actions::share_in_playground_action::Context;
use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Shares the selected code in the Rust Playground.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShareInPlaygroundIntention;

impl RsElementBaseIntentionAction for ShareInPlaygroundIntention {
    type Ctx = Context;

    fn text(&self) -> String {
        self.family_name()
    }

    fn family_name(&self) -> String {
        RsBundle::message("action.Rust.ShareInPlayground.text", &[])
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn function_like_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn starts_in_write_action(&self) -> bool {
        false
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<Context> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: Context) {
        todo!()
    }
}
