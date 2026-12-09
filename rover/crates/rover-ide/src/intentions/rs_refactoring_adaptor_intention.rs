//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/RsRefactoringAdaptorIntention.kt

use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, IntentionContext};
use crate::framework::editor::Editor;
use crate::framework::refactoring::RefactoringHandler;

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
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &SyntaxToken) {
        todo!()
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
