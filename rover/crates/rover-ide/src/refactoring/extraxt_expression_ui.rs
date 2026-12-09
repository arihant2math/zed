//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extraxtExpressionUi.kt

use rover_core::psi::element::{PsiElement, PsiNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExpr;

use crate::framework::editor::{Editor, ErrorHint};
use crate::framework::refactoring::{ChooserCandidate, ExtractExpressionUi, ReplaceChoice};

/// Asks the user which of `exprs` to extract, each presented by its text. `None` if the user
/// cancels.
pub fn show_expression_chooser(
    db: &RoverDb,
    editor: &Editor,
    ui: &mut (impl ExtractExpressionUi + ?Sized),
    exprs: &[PsiNode<RsExpr>],
) -> Option<PsiNode<RsExpr>> {
    let line_index = db.line_index(editor.file_id());
    let candidates = exprs
        .iter()
        .enumerate()
        .map(|(index, expr)| {
            let candidate = ChooserCandidate::new(index as u32, expr.text(db));
            match &line_index {
                Some(line_index) if expr.file_id() == Some(editor.file_id()) => {
                    candidate.with_highlight_range(line_index, expr.text_range())
                }
                _ => candidate,
            }
        })
        .collect();
    let index = ui.choose_target("Expressions".to_owned(), candidates)?;
    exprs.get(index).cloned()
}

/// Asks the user whether to replace only `expr` or all of its `occurrences`, and returns the
/// expressions to replace. The user is only asked if there are several occurrences. `None` if
/// the user cancels.
pub fn show_occurrences_chooser(
    _db: &RoverDb,
    _editor: &Editor,
    ui: &mut (impl ExtractExpressionUi + ?Sized),
    expr: &PsiNode<RsExpr>,
    occurrences: &[PsiNode<RsExpr>],
) -> Option<Vec<PsiNode<RsExpr>>> {
    if occurrences.len() <= 1 {
        return Some(vec![expr.clone()]);
    }
    let choice =
        ui.choose_occurrences("Multiple occurrences found".to_owned(), occurrences.len())?;
    Some(match choice {
        ReplaceChoice::All => occurrences.to_vec(),
        ReplaceChoice::No => vec![expr.clone()],
    })
}

/// Reports why "Introduce Parameter" can't be applied.
pub fn show_error_message_for_extract_parameter(editor: &mut Editor, message: &str) {
    editor.add_error_hint(ErrorHint {
        text: message.to_owned(),
        position: None,
    });
}
