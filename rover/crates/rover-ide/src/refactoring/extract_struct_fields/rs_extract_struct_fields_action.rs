//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractStructFields/RsExtractStructFieldsAction.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsStructItem;
use rover_syntax::red::SyntaxToken;

use crate::framework::editor::Editor;
use crate::framework::refactoring::{RefactoringContext, RefactoringHandler};
use crate::refactoring::generate::StructMember;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RsExtractStructFieldsContext {
    pub struct_: PsiNode<RsStructItem>,
    pub fields: Vec<StructMember>,
    pub name: String,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RsExtractStructFieldsAction;

impl RefactoringHandler for RsExtractStructFieldsAction {
    fn is_available_on_element_in_editor_and_file(
        &self,
        db: &RoverDb,
        _element: &SyntaxToken,
        editor: &Editor,
        file: &RsFileBase,
    ) -> bool {
        find_applicable_context(db, editor, file).is_some()
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        todo!()
    }
}

fn find_applicable_context(
    db: &RoverDb,
    editor: &Editor,
    file: &RsFileBase,
) -> Option<PsiNode<RsStructItem>> {
    todo!()
}
