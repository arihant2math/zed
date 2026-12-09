//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/inlineFunction/RsInlineFunctionHandler.kt

use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::psi::rs_file::RsFileBase;
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::red::SyntaxToken;

use crate::framework::editor::Editor;
use crate::framework::editor_ext::EditorExt;
use crate::framework::refactoring::{RefactoringContext, RefactoringHandler};

/// The "Inline" refactoring of functions and methods.
pub struct RsInlineFunctionHandler;

impl RsInlineFunctionHandler {
    const HELP_ID: &'static str = "refactoring.inlineMethod";

    pub fn is_enabled_on_element(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        self.can_inline_element(db, element)
    }

    /// Inlines `element`, a function, at the reference under the caret of `ctx.editor`, or
    /// everywhere if there is no reference under the caret.
    pub fn inline_element(&self, ctx: &mut RefactoringContext<'_>, element: &AnyRsElement) {
        todo!()
    }

    pub fn can_inline_element_in_editor(
        &self,
        db: &RoverDb,
        element: &AnyRsElement,
        _editor: Option<&Editor>,
    ) -> bool {
        self.can_inline_element(db, element)
    }

    /// Whether `element` is a function whose navigation element is a function too.
    pub fn can_inline_element(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        todo!()
    }

    /// Asks the user how to inline `function` and runs the refactoring.
    fn show_inline_dialog(
        &self,
        ctx: &mut RefactoringContext<'_>,
        function: PsiNode<RsFunction>,
        reference: Option<Box<dyn RsReference>>,
        allow_inline_this_only: bool,
    ) {
        todo!()
    }

    fn error_hint(&self, editor: &mut Editor, message: String) {
        editor.show_error_hint(message);
    }
}

impl RefactoringHandler for RsInlineFunctionHandler {
    fn is_available_on_element_in_editor_and_file(
        &self,
        db: &RoverDb,
        element: &SyntaxToken,
        editor: &Editor,
        file: &RsFileBase,
    ) -> bool {
        todo!()
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        todo!()
    }
}
