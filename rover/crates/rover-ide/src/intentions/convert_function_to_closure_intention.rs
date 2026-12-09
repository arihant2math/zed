//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ConvertFunctionToClosureIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Converts a local function into a closure bound by a `let` declaration.
#[derive(Debug, Clone, Copy, Default)]
pub struct ConvertFunctionToClosureIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConvertFunctionToClosureIntentionContext {
    pub target_function: PsiNode<RsFunction>,
}

impl RsElementBaseIntentionAction for ConvertFunctionToClosureIntention {
    type Ctx = ConvertFunctionToClosureIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.convert.function.to.closure", &[])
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
    ) -> Option<ConvertFunctionToClosureIntentionContext> {
        todo!()
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: ConvertFunctionToClosureIntentionContext,
    ) {
        self.do_invoke(ctx, &applicable.target_function)
    }
}

impl ConvertFunctionToClosureIntention {
    /// Replaces `function` with a `let` declaration of an equivalent closure and moves the caret
    /// after it if there is an editor.
    pub fn do_invoke(&self, ctx: &mut ActionContext<'_>, function: &PsiNode<RsFunction>) {
        todo!()
    }
}
