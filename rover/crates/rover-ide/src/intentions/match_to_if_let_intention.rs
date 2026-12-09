//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/MatchToIfLetIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsMatchBody, RsMatchExpr};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Converts a `match` without guards into a chain of `if let ... else if let ... else`.
#[derive(Debug, Clone, Copy, Default)]
pub struct MatchToIfLetIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MatchToIfLetIntentionContext {
    pub match_: PsiNode<RsMatchExpr>,
    pub match_target: PsiNode<RsExpr>,
    pub match_body: PsiNode<RsMatchBody>,
}

impl RsElementBaseIntentionAction for MatchToIfLetIntention {
    type Ctx = MatchToIfLetIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.convert.match.statement.to.if.let", &[])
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
    ) -> Option<MatchToIfLetIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: MatchToIfLetIntentionContext) {
        todo!()
    }
}

/// Whether `expr` is `()` or an empty block.
fn is_expr_empty(db: &RoverDb, expr: Option<&PsiNode<RsExpr>>) -> bool {
    todo!()
}
