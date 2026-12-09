//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ShareInPlaygroundIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::notifications::LoggingNotificationSink;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::actions::share_in_playground_action::{
    Context, ShareInPlaygroundAction, ShareInPlaygroundUi,
};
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
        _db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<Context> {
        let file = RsFile::from_root(&element.parent()?.root())?;
        let selected_text = editor.selected_text()?;
        Some(Context {
            file,
            text: selected_text.to_owned(),
            has_selection: true,
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: Context) {
        ShareInPlaygroundAction::perform_action(
            ctx.db,
            &applicable,
            &mut ExplicitInvocation,
            &LoggingNotificationSink,
        );
    }
}

/// The user chose to share the code by invoking the intention, so there is nothing to confirm.
struct ExplicitInvocation;

impl ShareInPlaygroundUi for ExplicitInvocation {
    fn confirm_share(&mut self, _title: &str, _message: &str) -> bool {
        true
    }
}
