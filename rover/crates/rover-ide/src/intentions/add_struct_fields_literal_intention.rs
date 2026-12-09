//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddStructFieldsLiteralIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsStructLiteral;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Replaces `..` (and the base struct after it) in a struct literal with the missing fields.
#[derive(Debug, Clone, Copy, Default)]
pub struct AddStructFieldsLiteralIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AddStructFieldsLiteralIntentionContext {
    pub struct_literal: PsiNode<RsStructLiteral>,
}

impl RsElementBaseIntentionAction for AddStructFieldsLiteralIntention {
    type Ctx = AddStructFieldsLiteralIntentionContext;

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
    ) -> Option<AddStructFieldsLiteralIntentionContext> {
        todo!()
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: AddStructFieldsLiteralIntentionContext,
    ) {
        todo!()
    }
}

impl AddStructFieldsLiteralIntention {
    /// Deletes `..` and the base struct expression following it.
    pub(crate) fn remove_dots_and_base_struct(
        ctx: &mut ActionContext<'_>,
        struct_literal: &PsiNode<RsStructLiteral>,
    ) {
        todo!()
    }
}
