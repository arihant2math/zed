//! Ported from intellij-rust: src/main/kotlin/org/rust/openapiext/Editor.kt

use rover_base::text::TextSize;
use rover_core::psi::element::PsiElement;
use rover_db::RoverDb;

use crate::framework::editor::{Editor, ErrorHint, HintPosition};

pub trait EditorExt {
    /// Moves the caret to an offset in the file of `context`: the original editor when this
    /// editor operates on a macro expansion copy and `context` belongs to the original file.
    fn move_caret_to_offset_with_context(
        &mut self,
        db: &RoverDb,
        context: &impl PsiElement,
        absolute_offset_in_file: TextSize,
    );

    /// Selects a range of the file of `context`, see
    /// [`EditorExt::move_caret_to_offset_with_context`].
    fn set_selection_with_context(
        &mut self,
        db: &RoverDb,
        context: &impl PsiElement,
        start_offset: TextSize,
        end_offset: TextSize,
    );

    fn show_error_hint_with_position(&mut self, text: impl Into<String>, position: HintPosition);

    fn show_error_hint(&mut self, text: impl Into<String>);
}

impl EditorExt for Editor {
    fn move_caret_to_offset_with_context(
        &mut self,
        db: &RoverDb,
        context: &impl PsiElement,
        absolute_offset_in_file: TextSize,
    ) {
        target_editor(self, db, context).move_caret_to_offset(absolute_offset_in_file);
    }

    fn set_selection_with_context(
        &mut self,
        db: &RoverDb,
        context: &impl PsiElement,
        start_offset: TextSize,
        end_offset: TextSize,
    ) {
        target_editor(self, db, context).set_selection(start_offset, end_offset);
    }

    fn show_error_hint_with_position(&mut self, text: impl Into<String>, position: HintPosition) {
        self.unwrap_editor().add_error_hint(ErrorHint {
            text: text.into(),
            position: Some(position),
        });
    }

    fn show_error_hint(&mut self, text: impl Into<String>) {
        self.unwrap_editor().add_error_hint(ErrorHint {
            text: text.into(),
            position: None,
        });
    }
}

fn target_editor<'e>(
    editor: &'e mut Editor,
    db: &RoverDb,
    context: &impl PsiElement,
) -> &'e mut Editor {
    let is_in_original_file = editor
        .macro_expansion_context()
        .is_some_and(|it| context.containing_file(db).as_ref() == Some(&it.original_file));
    if is_in_original_file {
        &mut editor
            .macro_expansion_context_mut()
            .expect("invariant: checked above")
            .original_editor
    } else {
        editor
    }
}
