//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/convertStruct/RsConvertToNamedFieldsAction.kt

use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{AnyRsFieldsOwner, RsFieldsOwner};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::names_validator::is_valid_rust_variable_identifier;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::find_element_at;
use crate::framework::editor::Editor;
use crate::framework::refactoring::{RefactoringContext, RefactoringHandler};
use crate::refactoring::convert_struct::RsConvertToNamedFieldsProcessor;

pub struct RsConvertToNamedFieldsAction;

impl RsConvertToNamedFieldsAction {
    /// The indices of the names that are not valid identifiers for fields.
    pub fn invalid_name_indices(names: &[String]) -> Vec<usize> {
        names
            .iter()
            .enumerate()
            .filter(|(_, name)| !is_valid_rust_variable_identifier(name))
            .map(|(index, _)| index)
            .collect()
    }
}

impl RefactoringHandler for RsConvertToNamedFieldsAction {
    fn is_available_on_element_in_editor_and_file(
        &self,
        db: &RoverDb,
        element: &SyntaxToken,
        _editor: &Editor,
        _file: &RsFileBase,
    ) -> bool {
        let Some(parent) = element.parent() else {
            return false;
        };
        PsiNode::new(RsNode::from(parent))
            .ancestor_or_self::<AnyRsFieldsOwner>(db)
            .is_some_and(|owner| RsFieldsOwner::tuple_fields(&owner, db).is_some())
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        let Some(root) = ctx.db.rust_syntax(ctx.editor.file_id()) else {
            return;
        };
        let Some(parent) =
            find_element_at(&root, ctx.editor.caret_offset()).and_then(|element| element.parent())
        else {
            return;
        };
        let Some(element) =
            PsiNode::new(RsNode::from(parent)).ancestor_or_self::<AnyRsFieldsOwner>(ctx.db)
        else {
            return;
        };
        let Some(processor) = RsConvertToNamedFieldsProcessor::new(ctx.db, element, true) else {
            return;
        };
        let usages = processor.find_usages(ctx.db);
        if processor
            .perform_refactoring(ctx.db, &usages, &mut ctx.transaction)
            .is_err()
        {
            tracing::warn!("failed to convert struct to named fields");
        }
    }
}
