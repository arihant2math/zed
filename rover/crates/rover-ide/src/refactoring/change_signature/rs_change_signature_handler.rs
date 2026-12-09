//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/changeSignature/RsChangeSignatureHandler.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::red::SyntaxToken;

use crate::framework::editor::Editor;
use crate::framework::refactoring::{
    ChangeSignatureData, ChangeSignatureInput, RefactoringContext, RefactoringHandler,
};
use crate::refactoring::change_signature::RsChangeFunctionSignatureConfig;

/// The "Change Signature" refactoring of functions and methods.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsChangeSignatureHandler;

impl RsChangeSignatureHandler {
    pub fn target_not_found_message(&self) -> String {
        RsBundle::message(
            "dialog.message.caret.should.be.positioned.at.function.or.method",
            &[],
        )
    }

    /// The function `element` belongs to, or the function called at `element`. Stops at the
    /// enclosing block.
    pub fn find_target_member(
        &self,
        db: &RoverDb,
        element: &SyntaxToken,
    ) -> Option<PsiNode<RsFunction>> {
        todo!()
    }

    /// Changes the signature of the single function of `elements`.
    pub fn invoke_on_elements(&self, ctx: &mut RefactoringContext<'_>, elements: &[AnyRsElement]) {
        todo!()
    }

    fn invoke_on_function(&self, ctx: &mut RefactoringContext<'_>, function: &PsiNode<RsFunction>) {
        todo!()
    }

    fn show_refactoring_dialog(
        &self,
        ctx: &mut RefactoringContext<'_>,
        function: &PsiNode<RsFunction>,
    ) {
        todo!()
    }

    pub fn is_change_signature_available(db: &RoverDb, function: &PsiNode<RsFunction>) -> bool {
        RsChangeSignatureHandler::check_function(db, function).is_none()
    }

    /// Why the signature of `function` cannot be changed, if it cannot.
    fn check_function(db: &RoverDb, function: &PsiNode<RsFunction>) -> Option<String> {
        todo!()
    }
}

impl RefactoringHandler for RsChangeSignatureHandler {
    fn is_available_on_element_in_editor_and_file(
        &self,
        db: &RoverDb,
        element: &SyntaxToken,
        _editor: &Editor,
        _file: &RsFileBase,
    ) -> bool {
        self.find_target_member(db, element).is_some()
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        todo!()
    }
}

fn show_cannot_refactor_error_hint(editor: &mut Editor, message: &str) {
    todo!()
}

/// Lets the user edit `config` and runs the refactoring with the result.
fn show_change_function_signature_dialog(
    ctx: &mut RefactoringContext<'_>,
    config: RsChangeFunctionSignatureConfig,
) {
    todo!()
}

fn change_signature_data(
    db: &RoverDb,
    config: &RsChangeFunctionSignatureConfig,
) -> ChangeSignatureData {
    todo!()
}

/// Applies the answer of the user to `config`; the error describes invalid input.
fn apply_change_signature_input(
    db: &RoverDb,
    config: &mut RsChangeFunctionSignatureConfig,
    input: ChangeSignatureInput,
) -> Result<(), String> {
    todo!()
}

/// The trait method `function` implements, if the user chooses to change it instead.
fn get_super_method(db: &RoverDb, function: &PsiNode<RsFunction>) -> Option<PsiNode<RsFunction>> {
    todo!()
}
