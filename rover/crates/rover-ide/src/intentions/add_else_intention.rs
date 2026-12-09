//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddElseIntention.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiInsertionPlace;

#[derive(Debug, Clone, Copy, Default)]
pub struct AddElseIntention;

impl RsElementBaseIntentionAction for AddElseIntention {
    type Ctx = PsiInsertionPlace;

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.else.branch.to.this.if.statement", &[])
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
    ) -> Option<PsiInsertionPlace> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: PsiInsertionPlace) {
        todo!()
    }
}
