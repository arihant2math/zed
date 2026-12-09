//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddRemainingArmsIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::check_match::Pattern;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsMatchExpr};
use rover_syntax::red::SyntaxToken;

use crate::fixes::add_remaining_arms_fix::{AddRemainingArmsFix, ArmsInsertionPlace};
use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

#[derive(Debug, Clone, Copy, Default)]
pub struct AddRemainingArmsIntention;

pub struct AddRemainingArmsIntentionContext {
    pub match_expr: PsiNode<RsMatchExpr>,
    pub expr: PsiNode<RsExpr>,
    pub patterns: Vec<Pattern>,
    pub place: ArmsInsertionPlace,
}

impl RsElementBaseIntentionAction for AddRemainingArmsIntention {
    type Ctx = AddRemainingArmsIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.remaining.patterns", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AddRemainingArmsIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AddRemainingArmsIntentionContext) {
        todo!()
    }
}

impl AddRemainingArmsIntention {
    fn create_quick_fix(
        &self,
        match_expr: &PsiNode<RsMatchExpr>,
        patterns: Vec<Pattern>,
    ) -> AddRemainingArmsFix {
        todo!()
    }
}
