//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ToggleIgnoreTestIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Adds `#[ignore]` to a test function or removes it.
#[derive(Debug, Clone, Copy, Default)]
pub struct ToggleIgnoreTestIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ToggleIgnoreTestIntentionContext {
    pub element: PsiNode<RsFunction>,
}

impl RsElementBaseIntentionAction for ToggleIgnoreTestIntention {
    type Ctx = ToggleIgnoreTestIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.toggle.ignore.for.tests", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<ToggleIgnoreTestIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: ToggleIgnoreTestIntentionContext) {
        todo!()
    }
}
