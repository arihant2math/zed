//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddStructFieldsPatIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPat;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Replaces `..` in a struct or tuple struct pattern with the remaining fields.
#[derive(Debug, Clone, Copy, Default)]
pub struct AddStructFieldsPatIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AddStructFieldsPatIntentionContext {
    pub struct_pat: PsiNode<RsPat>,
}

impl RsElementBaseIntentionAction for AddStructFieldsPatIntention {
    type Ctx = AddStructFieldsPatIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.replace.with.actual.fields", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AddStructFieldsPatIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AddStructFieldsPatIntentionContext) {
        todo!()
    }
}
