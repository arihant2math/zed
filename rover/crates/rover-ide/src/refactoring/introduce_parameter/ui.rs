//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/introduceParameter/ui.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::RsFunctionExt;
use rover_syntax::generated::nodes::RsFunction;

use crate::framework::refactoring::{ChooserCandidate, ExtractExpressionUi, RefactoringContext};

/// Lets the user choose the function to introduce the parameter to; `None` if the user
/// cancels.
pub fn show_enclosing_functions_chooser(
    ctx: &mut RefactoringContext<'_>,
    methods: &[PsiNode<RsFunction>],
) -> Option<PsiNode<RsFunction>> {
    let candidates = methods
        .iter()
        .enumerate()
        .map(|(index, method)| ChooserCandidate::new(index as u32, method.title(ctx.db)))
        .collect();
    let title = RsBundle::message("introduce.parameter.to.method", &[]);
    let index = ctx.ui.choose_method(title, candidates)?;
    methods.get(index).cloned()
}
