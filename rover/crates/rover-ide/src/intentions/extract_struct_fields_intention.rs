//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ExtractStructFieldsIntention.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, IntentionAction, IntentionContext};
use crate::framework::editor::Editor;
use crate::framework::refactoring::RefactoringHandler;
use crate::intentions::{
    RsRefactoringAdaptorIntention, find_applicable_refactoring_ctx, invoke_refactoring_ctx,
};
use crate::refactoring::extract_struct_fields::RsExtractStructFieldsAction;

#[derive(Debug, Clone, Copy, Default)]
pub struct ExtractStructFieldsIntention;

impl RsRefactoringAdaptorIntention for ExtractStructFieldsIntention {
    fn text(&self) -> String {
        RsBundle::message("action.Rust.RsExtractStructFields.intention.text", &[])
    }

    fn family_name(&self) -> String {
        RsRefactoringAdaptorIntention::text(self)
    }

    fn refactoring_action(&self) -> Box<dyn RefactoringHandler> {
        Box::new(RsExtractStructFieldsAction)
    }
}

impl IntentionAction for ExtractStructFieldsIntention {
    fn text(&self) -> String {
        RsRefactoringAdaptorIntention::text(self)
    }

    fn family_name(&self) -> String {
        RsRefactoringAdaptorIntention::family_name(self)
    }

    fn find_applicable_ctx(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<IntentionContext> {
        find_applicable_refactoring_ctx(self, db, editor, element)
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: IntentionContext) {
        invoke_refactoring_ctx(self, ctx, applicable)
    }

    fn starts_in_write_action(&self) -> bool {
        false
    }
}
