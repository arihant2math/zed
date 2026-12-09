//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/macroExpansion/RsShowMacroExpansionActions.kt

use rover_base::bundle::RsBundle;
use rover_core::macros::errors::GetMacroExpansionError;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{AnyRsPossibleMacroCall, RsPossibleMacroCallPsiElementExt};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;

use crate::actions::macro_expansion::macro_expansion_view_utils::{
    MacroExpansionView, MacroExpansionViewDetails, expand_macro_for_view_with_progress,
    show_macro_expansion_popup,
};
use crate::framework::action::find_element_at;
use crate::framework::editor::Editor;
use crate::framework::editor_ext::EditorExt;

/// Base of the actions showing the expansion of the macro call under the caret.
pub trait RsShowMacroExpansionActionBase {
    fn expand_recursively(&self) -> bool;

    /// Whether the action is enabled and visible: the caret is in a macro call.
    fn is_enabled_and_visible(&self, db: &RoverDb, editor: &Editor) -> bool {
        get_macro_under_caret(db, editor).is_some()
    }

    /// Expands the macro under the caret in `editor` and shows the expansion or the error.
    /// Returns the view to show, if any.
    fn perform_for_context(&self, db: &RoverDb, editor: &mut Editor) -> Option<MacroExpansionView> {
        let macro_to_expand = get_macro_under_caret(db, editor)?;
        match expand_macro_for_view_with_progress(db, &macro_to_expand, self.expand_recursively()) {
            Ok(expansion_details) => self.show_expansion(db, editor, expansion_details),
            Err(error) => {
                self.show_error(editor, error);
                None
            }
        }
    }

    /// Overridable to avoid actually creating a view, e.g. in tests.
    fn show_expansion(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        expansion_details: MacroExpansionViewDetails,
    ) -> Option<MacroExpansionView> {
        show_macro_expansion_popup(db, editor, &expansion_details)
    }

    fn show_error(&self, editor: &mut Editor, error: GetMacroExpansionError) {
        show_macro_expansion_error(editor, &error);
    }
}

pub fn show_macro_expansion_error(editor: &mut Editor, error: &GetMacroExpansionError) {
    editor.show_error_hint(RsBundle::message(
        "macro.expansion.error.start",
        &[&error.to_user_viewable_message()],
    ));
}

/// Action for showing recursive expansion of ordinary macros (not procedural or custom derives).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsShowRecursiveMacroExpansionAction;

impl RsShowMacroExpansionActionBase for RsShowRecursiveMacroExpansionAction {
    fn expand_recursively(&self) -> bool {
        true
    }
}

/// Action for showing first-level expansion of ordinary macros (not procedural or custom derives).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsShowSingleStepMacroExpansionAction;

impl RsShowMacroExpansionActionBase for RsShowSingleStepMacroExpansionAction {
    fn expand_recursively(&self) -> bool {
        false
    }
}

/// Returns the closest macro call around the caret of `editor` if it's present.
pub fn get_macro_under_caret(db: &RoverDb, editor: &Editor) -> Option<AnyRsPossibleMacroCall> {
    let file = RsFile::from_file_id(db, editor.file_id())?;
    let root = file.syntax_node(db).syntax().clone();
    let element_under_caret = find_element_at(&root, editor.caret_offset())?;
    let element = PsiNode::new(RsNode::from(element_under_caret.parent()?));
    element.context_macro_call(db)
}
