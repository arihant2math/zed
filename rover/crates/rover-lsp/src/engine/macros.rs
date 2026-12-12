//! Macro expansion previews.

use rover_core::macros::errors::GetMacroExpansionError;
use rover_core::macros::{MacroExpansionRsPossibleMacroCallExt, parse_expanded_text_with_context};
use rover_core::psi::ext::{
    AnyRsPossibleMacroCall, RsPossibleMacroCall, RsPossibleMacroCallExt, RsPossibleMacroCallKind,
};
use rover_core::psi::rs_proc_macro_psi_util::RsProcMacroPsiUtil;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_ide::actions::macro_expansion::{
    MacroExpansionViewDetails, expand_macro_for_view_with_progress, get_macro_under_caret,
    show_macro_expansion_popup,
};
use rover_ide::framework::{Editor, FilePosition};

use crate::protocol::{ExpandedMacro, MacroExpansion, MacroKind};

/// The text of the expansion of `call` with nested macro calls expanded `depth` levels deep.
fn expansion_text(db: &RoverDb, call: &AnyRsPossibleMacroCall, depth: u32) -> String {
    call.expand_macros_recursively(db, depth, true, &|db, call| call.expansion(db))
}

/// The expansion of the macro call at `position`, formatted: recursive, or `step` levels deep.
pub fn expand(
    db: &RoverDb,
    position: FilePosition,
    recursive: bool,
    step: Option<u32>,
) -> Option<MacroExpansion> {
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
    let depth = if recursive {
        u32::MAX
    } else {
        step.unwrap_or(1).max(1)
    };
    let details = expand_macro_for_view_with_progress(db, &call, recursive).and_then(|details| {
        if depth == 1 || recursive {
            return Ok(details);
        }
        let text = expansion_text(db, &call, depth);
        let context = call.expansion_context(db);
        let expansion = parse_expanded_text_with_context(db, context, &RsPsiFactory::new(), &text)
            .ok_or(GetMacroExpansionError::MemExpParsingError {
                expansion_text: text,
                context,
            })?;
        Ok(MacroExpansionViewDetails {
            expansion,
            ..details
        })
    });
    let details = match details {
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
    let can_expand_further =
        !recursive && expansion_text(db, &call, depth) != expansion_text(db, &call, depth + 1);
    Some(MacroExpansion {
        title: view.title,
        macro_name,
        macro_kind,
        can_expand_further,
        expansion: view.text,
        error: None,
    })
}

/// `rust-analyzer/expandMacro`: the recursive expansion of the macro call at `position`.
pub fn expand_recursively(db: &RoverDb, position: FilePosition) -> Option<ExpandedMacro> {
    let expansion = expand(db, position, true, None)?;
    if expansion.error.is_some() {
        return None;
    }
    Some(ExpandedMacro {
        name: expansion.macro_name,
        expansion: expansion.expansion,
    })
}
