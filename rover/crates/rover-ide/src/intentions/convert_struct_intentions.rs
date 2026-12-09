//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ConvertStructIntentions.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, IntentionAction, IntentionContext};
use crate::framework::editor::Editor;
use crate::framework::refactoring::RefactoringHandler;
use crate::intentions::{
    RsRefactoringAdaptorIntention, find_applicable_refactoring_ctx, invoke_refactoring_ctx,
};
use crate::refactoring::convert_struct::{RsConvertToNamedFieldsAction, RsConvertToTupleAction};

#[derive(Debug, Clone, Copy, Default)]
pub struct ConvertToStructIntention;

impl RsRefactoringAdaptorIntention for ConvertToStructIntention {
    fn text(&self) -> String {
        RsBundle::message("intention.name.convert.to.struct", &[])
    }

    fn family_name(&self) -> String {
        RsRefactoringAdaptorIntention::text(self)
    }

    fn refactoring_action(&self) -> Box<dyn RefactoringHandler> {
        Box::new(RsConvertToNamedFieldsAction)
    }
}

impl IntentionAction for ConvertToStructIntention {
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

#[derive(Debug, Clone, Copy, Default)]
pub struct ConvertToTupleIntention;

impl RsRefactoringAdaptorIntention for ConvertToTupleIntention {
    fn text(&self) -> String {
        RsBundle::message("intention.name.convert.to.tuple", &[])
    }

    fn family_name(&self) -> String {
        RsRefactoringAdaptorIntention::text(self)
    }

    fn refactoring_action(&self) -> Box<dyn RefactoringHandler> {
        Box::new(RsConvertToTupleAction)
    }
}

impl IntentionAction for ConvertToTupleIntention {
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
