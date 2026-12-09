//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/SimplifyBooleanExpressionIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExpr;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Simplifies the outermost boolean expression at the caret that can be simplified.
#[derive(Debug, Clone, Copy, Default)]
pub struct SimplifyBooleanExpressionIntention;

impl RsElementBaseIntentionAction for SimplifyBooleanExpressionIntention {
    type Ctx = PsiNode<RsExpr>;

    fn text(&self) -> String {
        RsBundle::message("intention.name.simplify.boolean.expression", &[])
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.simplify.boolean.expression", &[])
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
