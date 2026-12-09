//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/RsRefactoringAdaptorIntention.kt

use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, IntentionContext};
use crate::framework::editor::Editor;
use crate::framework::refactoring::{
    RefactoringConflict, RefactoringContext, RefactoringHandler, RefactoringPrepareData,
    RefactoringUi, RefactoringUserInput,
};

/// An intention that runs an editor refactoring at the caret.
///
/// Implementors implement [`crate::framework::action::IntentionAction`] by delegating to
/// [`find_applicable_refactoring_ctx`] and [`invoke_refactoring_ctx`]; refactorings start their
/// own write action, so such intentions don't.
pub trait RsRefactoringAdaptorIntention: Send + Sync {
    fn text(&self) -> String;

    fn family_name(&self) -> String;

    fn refactoring_action(&self) -> Box<dyn RefactoringHandler>;

    fn is_available(&self, db: &RoverDb, editor: &Editor, element: &SyntaxToken) -> bool {
        let Some(file) = containing_file(element) else {
            return false;
        };
        self.refactoring_action()
            .is_available_on_element_in_editor_and_file(db, element, editor, &file)
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &SyntaxToken) {
        let Some(file) = containing_file(element) else {
            return;
        };
        let db = ctx.db;
        let Some(editor) = ctx.editor.as_deref_mut() else {
            tracing::error!("a refactoring intention is invoked without an editor");
            return;
        };
        let mut no_ui = NoRefactoringUi;
        let ui: &mut dyn RefactoringUi = match ctx.ui.as_deref_mut() {
            Some(ui) => ui,
            None => &mut no_ui,
        };
        let mut refactoring_ctx = RefactoringContext::new(db, editor, file, ui);
        refactoring_ctx.transaction = std::mem::take(&mut ctx.transaction);
        self.refactoring_action().invoke(&mut refactoring_ctx);
        ctx.transaction = refactoring_ctx.transaction;
    }
}

fn containing_file(element: &SyntaxToken) -> Option<RsFileBase> {
    RsFileBase::from_root(&element.parent()?.root())
}

/// The UI of a context without one: the user cancels every step and refuses every conflict.
struct NoRefactoringUi;

impl RefactoringUi for NoRefactoringUi {
    fn request(&mut self, _data: RefactoringPrepareData) -> Option<RefactoringUserInput> {
        None
    }

    fn confirm_conflicts(&mut self, _conflicts: &[RefactoringConflict]) -> bool {
        false
    }
}

/// The context of `intention` at `element`: the element itself if the refactoring is available.
pub fn find_applicable_refactoring_ctx<T: RsRefactoringAdaptorIntention>(
    intention: &T,
    db: &RoverDb,
    editor: &Editor,
    element: &SyntaxToken,
) -> Option<IntentionContext> {
    intention
        .is_available(db, editor, element)
        .then(|| IntentionContext::new(intention.text(), element.clone()))
}

/// Runs the refactoring of `intention` at the element collected by
/// [`find_applicable_refactoring_ctx`].
pub fn invoke_refactoring_ctx<T: RsRefactoringAdaptorIntention>(
    intention: &T,
    ctx: &mut ActionContext<'_>,
    applicable: IntentionContext,
) {
    match applicable.downcast::<SyntaxToken>() {
        Some(element) => intention.invoke(ctx, &element),
        None => tracing::error!(
            "intention `{}` invoked with a foreign context",
            intention.family_name()
        ),
    }
}
