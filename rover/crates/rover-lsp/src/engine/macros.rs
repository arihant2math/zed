//! Macro expansion previews.

use rover_core::psi::ext::{RsPossibleMacroCall, RsPossibleMacroCallExt, RsPossibleMacroCallKind};
use rover_core::psi::rs_proc_macro_psi_util::RsProcMacroPsiUtil;
use rover_db::RoverDb;
use rover_ide::actions::macro_expansion::{
    expand_macro_for_view_with_progress, get_macro_under_caret, show_macro_expansion_popup,
};
use rover_ide::framework::{Editor, FilePosition};

use crate::protocol::{ExpandedMacro, MacroExpansion, MacroKind};

/// The expansion of the macro call at `position`, formatted.
pub fn expand(db: &RoverDb, position: FilePosition, recursive: bool) -> Option<MacroExpansion> {
    let mut editor = Editor::for_file(db, position.file_id)?;
    editor.move_caret_to_offset(position.offset);
    let call = get_macro_under_caret(db, &editor)?;
    let macro_name = call.path(db).map(|path| path.text(db)).unwrap_or_default();
    let macro_kind = match call.possible_macro_call_kind() {
        RsPossibleMacroCallKind::MacroCall(_) => MacroKind::MacroCall,
        RsPossibleMacroCallKind::MetaItem(meta) => {
            if RsProcMacroPsiUtil::can_be_custom_derive(db, &meta) {
                MacroKind::Derive
            } else {
                MacroKind::Attribute
            }
        }
    };
    let details = match expand_macro_for_view_with_progress(db, &call, recursive) {
        Ok(details) => details,
        Err(error) => {
            return Some(MacroExpansion {
                title: macro_name.clone(),
                macro_name,
                macro_kind,
                expansion: String::new(),
                can_expand_further: false,
                error: Some(format!("{error:?}")),
            });
        }
    };
    let view = show_macro_expansion_popup(db, &editor, &details)?;
    Some(MacroExpansion {
        title: view.title,
        macro_name,
        macro_kind,
        can_expand_further: !recursive,
        expansion: view.text,
        error: None,
    })
}

/// `rust-analyzer/expandMacro`: the recursive expansion of the macro call at `position`.
pub fn expand_recursively(db: &RoverDb, position: FilePosition) -> Option<ExpandedMacro> {
    let expansion = expand(db, position, true)?;
    if expansion.error.is_some() {
        return None;
    }
    Some(ExpandedMacro {
        name: expansion.macro_name,
        expansion: expansion.expansion,
    })
}
