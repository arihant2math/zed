//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/util/macros/RsIntentionInsideMacroExpansionEditor.kt

use rover_base::text::TextSize;
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_db::RoverDb;
use thiserror::Error;

use super::rs_intention_inside_macro_expansion_context::RsIntentionInsideMacroExpansionContext;
use crate::framework::editor::Editor;

/// An editor of the copy of a macro expansion an intention runs on. [`Self::editor`] is the
/// editor of the document of the copy; the original file and editor it stands for are its
/// macro expansion context.
pub struct RsIntentionInsideMacroExpansionEditor {
    pub editor: Editor,
    pub psi_file_copy: RsFile,
    pub initial_mapped_offset: Option<TextSize>,
    pub context: Option<RsIntentionInsideMacroExpansionContext>,
}

impl RsIntentionInsideMacroExpansionEditor {
    /// `None` if the document of `psi_file_copy` is not available.
    pub fn new(
        db: &RoverDb,
        psi_file_copy: RsFile,
        original_file: RsFileBase,
        original_editor: Editor,
        initial_mapped_offset: Option<TextSize>,
        context: Option<RsIntentionInsideMacroExpansionContext>,
    ) -> Option<RsIntentionInsideMacroExpansionEditor> {
        let document = db.document(psi_file_copy.file_id()?)?;
        let mut editor = Editor::new_inside_macro_expansion(document, original_file, original_editor);
        if let Some(offset) = initial_mapped_offset {
            editor.move_caret_to_offset(offset);
        }
        Some(RsIntentionInsideMacroExpansionEditor {
            editor,
            psi_file_copy,
            initial_mapped_offset,
            context,
        })
    }

    pub fn original_file(&self) -> &RsFileBase {
        &self
            .editor
            .macro_expansion_context()
            .expect("invariant: the editor is created inside a macro expansion")
            .original_file
    }

    pub fn original_editor(&self) -> &Editor {
        &self
            .editor
            .macro_expansion_context()
            .expect("invariant: the editor is created inside a macro expansion")
            .original_editor
    }

    pub fn original_editor_mut(&mut self) -> &mut Editor {
        &mut self
            .editor
            .macro_expansion_context_mut()
            .expect("invariant: the editor is created inside a macro expansion")
            .original_editor
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("It's unexpected to invoke this method on macro expansion fake editor")]
pub struct IntentionInsideMacroExpansionEditorUnsupportedOperationException;
