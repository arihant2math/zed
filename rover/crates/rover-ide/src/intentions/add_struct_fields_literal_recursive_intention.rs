//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddStructFieldsLiteralRecursiveIntention.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::{
    AddStructFieldsLiteralIntention, AddStructFieldsLiteralIntentionContext,
    RsElementBaseIntentionAction,
};

/// Like [`AddStructFieldsLiteralIntention`], but also fills the fields of nested struct
/// literals.
#[derive(Debug, Clone, Copy, Default)]
pub struct AddStructFieldsLiteralRecursiveIntention;

impl RsElementBaseIntentionAction for AddStructFieldsLiteralRecursiveIntention {
    type Ctx = AddStructFieldsLiteralIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.recursively.replace.with.actual.fields", &[])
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
        AddStructFieldsLiteralIntention.find_applicable_context(db, editor, element)
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: AddStructFieldsLiteralIntentionContext,
    ) {
        AddStructFieldsLiteralIntention::replace_dots_with_missing_fields(
            ctx,
            &applicable.struct_literal,
            true,
        );
    }
}
