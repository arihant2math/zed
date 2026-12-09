//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/UnwrapToTryIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMethodCall;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Replaces `x.unwrap()` with `x?`.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnwrapToTryIntention;

impl RsElementBaseIntentionAction for UnwrapToTryIntention {
    type Ctx = PsiNode<RsMethodCall>;

    fn text(&self) -> String {
        RsBundle::message("intention.name.replace.unwrap.with.try", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<PsiNode<RsMethodCall>> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: PsiNode<RsMethodCall>) {
        todo!()
    }
}
