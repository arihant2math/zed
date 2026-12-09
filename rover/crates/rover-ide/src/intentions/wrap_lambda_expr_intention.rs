//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/WrapLambdaExprIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExpr;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Wraps the body of a closure in braces.
#[derive(Debug, Clone, Copy, Default)]
pub struct WrapLambdaExprIntention;

impl RsElementBaseIntentionAction for WrapLambdaExprIntention {
    /// The body of the closure.
    type Ctx = PsiNode<RsExpr>;

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.braces.to.lambda.expression", &[])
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
    ) -> Option<PsiNode<RsExpr>> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: PsiNode<RsExpr>) {
        todo!()
    }
}
