//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddImplIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::ext::AnyRsStructOrEnumItemElement;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiInsertionPlace;

#[derive(Debug, Clone, Copy, Default)]
pub struct AddImplIntention;

pub struct AddImplIntentionContext {
    pub type_: AnyRsStructOrEnumItemElement,
    pub type_name: String,
    pub place_for_impl: PsiInsertionPlace,
}

impl RsElementBaseIntentionAction for AddImplIntention {
    type Ctx = AddImplIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.impl.block", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AddImplIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AddImplIntentionContext) {
        todo!()
    }
}
