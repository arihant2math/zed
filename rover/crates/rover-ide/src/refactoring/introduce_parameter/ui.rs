//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/introduceParameter/ui.kt

use rover_core::psi::element::PsiNode;
use rover_syntax::generated::nodes::RsFunction;

use crate::framework::refactoring::RefactoringContext;

/// Lets the user choose the function to introduce the parameter to; `None` if the user
/// cancels.
pub fn show_enclosing_functions_chooser(
    ctx: &mut RefactoringContext<'_>,
    methods: &[PsiNode<RsFunction>],
) -> Option<PsiNode<RsFunction>> {
    todo!()
}
