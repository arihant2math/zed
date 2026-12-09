//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/MoveGuardToMatchArmIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsMatchArmGuard};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Moves the guard of a match arm into an `if` around the arm body.
#[derive(Debug, Clone, Copy, Default)]
pub struct MoveGuardToMatchArmIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MoveGuardToMatchArmIntentionContext {
    pub guard: PsiNode<RsMatchArmGuard>,
    pub guard_expr: PsiNode<RsExpr>,
    pub arm_body: PsiNode<RsExpr>,
}

impl RsElementBaseIntentionAction for MoveGuardToMatchArmIntention {
    type Ctx = MoveGuardToMatchArmIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.move.guard.inside.match.arm", &[])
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
    ) -> Option<MoveGuardToMatchArmIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: MoveGuardToMatchArmIntentionContext) {
        todo!()
    }
}
