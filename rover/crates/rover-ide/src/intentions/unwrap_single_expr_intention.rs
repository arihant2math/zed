//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/UnwrapSingleExprIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBlockExpr, RsExpr};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Removes the braces around a block consisting of a single expression or a single statement
/// of type `()`.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnwrapSingleExprIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UnwrapSingleExprIntentionContext {
    pub block_expr: PsiNode<RsBlockExpr>,
    pub expr: PsiNode<RsExpr>,
    /// The text of the intention, which says whether an expression or a statement is unwrapped.
    pub text: String,
}

impl RsElementBaseIntentionAction for UnwrapSingleExprIntention {
    type Ctx = UnwrapSingleExprIntentionContext;

    fn text(&self) -> String {
        String::new()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.name.remove.braces.from.single.expression", &[])
    }

    fn text_for(&self, ctx: &UnwrapSingleExprIntentionContext) -> String {
        ctx.text.clone()
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<UnwrapSingleExprIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: UnwrapSingleExprIntentionContext) {
        todo!()
    }
}
