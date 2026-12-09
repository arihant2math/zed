//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/introduceVariable/RsIntroduceVariableHandler.kt

use rover_base::openapiext::Testmark;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::framework::editor::Editor;
use crate::framework::refactoring::{RefactoringContext, RefactoringHandler};

pub struct RsIntroduceVariableHandler;

impl RefactoringHandler for RsIntroduceVariableHandler {
    fn is_available_on_element_in_editor_and_file(
        &self,
        _db: &RoverDb,
        _element: &SyntaxToken,
        _editor: &Editor,
        _file: &RsFileBase,
    ) -> bool {
        true
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        todo!()
    }
}

pub struct IntroduceVariableTestmarks;

impl IntroduceVariableTestmarks {
    pub const INVALID_NAME_PART: Testmark =
        Testmark::new("IntroduceVariableTestmarks.InvalidNamePart");
}
