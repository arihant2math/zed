//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extraxtExpressionUi.kt

use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExpr;

use crate::framework::editor::{Editor, ErrorHint};
use crate::framework::refactoring::ExtractExpressionUi;

/// Asks the user which of `exprs` to extract, each presented by its text. `None` if the user
/// cancels.
pub fn show_expression_chooser(
    db: &RoverDb,
    editor: &Editor,
    ui: &mut (impl ExtractExpressionUi + ?Sized),
    exprs: &[PsiNode<RsExpr>],
) -> Option<PsiNode<RsExpr>> {
    todo!()
}

/// Asks the user whether to replace only `expr` or all of its `occurrences`, and returns the
/// expressions to replace. The user is only asked if there are several occurrences. `None` if
/// the user cancels.
pub fn show_occurrences_chooser(
    db: &RoverDb,
    editor: &Editor,
    ui: &mut (impl ExtractExpressionUi + ?Sized),
    expr: &PsiNode<RsExpr>,
    occurrences: &[PsiNode<RsExpr>],
) -> Option<Vec<PsiNode<RsExpr>>> {
    todo!()
}

/// Reports why "Introduce Parameter" can't be applied.
pub fn show_error_message_for_extract_parameter(editor: &mut Editor, message: &str) {
    editor.add_error_hint(ErrorHint {
        text: message.to_owned(),
        position: None,
    });
}
