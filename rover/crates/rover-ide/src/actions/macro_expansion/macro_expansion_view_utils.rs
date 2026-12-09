//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/macroExpansion/MacroExpansionViewUtils.kt

use rover_core::macros::MacroExpansion;
use rover_core::macros::errors::GetMacroExpansionError;
use rover_core::psi::ext::AnyRsPossibleMacroCall;
use rover_db::RoverDb;

use crate::framework::editor::Editor;

/// Title and expansions of a macro to show them in the view.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MacroExpansionViewDetails {
    pub macro_to_expand: AnyRsPossibleMacroCall,
    pub title: String,
    pub expansion: MacroExpansion,
}

/// The content of the macro expansion view: the reformatted text of the expanded elements,
/// shown read-only with Rust highlighting.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MacroExpansionView {
    pub title: String,
    pub text: String,
}

/// Expands the macro for the view. Expansion is cancelable through the cancellation of the
/// current query.
pub fn expand_macro_for_view_with_progress(
    db: &RoverDb,
    ctx: &AnyRsPossibleMacroCall,
    expand_recursively: bool,
) -> Result<MacroExpansionViewDetails, GetMacroExpansionError> {
    expand_macro_for_view(db, ctx, expand_recursively)
}

/// Prepares the macro expansion for showing in a floating popup. `None` if the expansion
/// has no elements.
pub fn show_macro_expansion_popup(
    db: &RoverDb,
    editor: &Editor,
    expansion_details: &MacroExpansionViewDetails,
) -> Option<MacroExpansionView> {
    todo!()
}

fn expand_macro_for_view(
    db: &RoverDb,
    macro_to_expand: &AnyRsPossibleMacroCall,
    expand_recursively: bool,
) -> Result<MacroExpansionViewDetails, GetMacroExpansionError> {
    todo!()
}

fn get_macro_expansion_view_title(
    db: &RoverDb,
    macro_to_expand: &AnyRsPossibleMacroCall,
    expand_recursively: bool,
) -> String {
    todo!()
}

fn get_macro_expansions(
    db: &RoverDb,
    macro_to_expand: &AnyRsPossibleMacroCall,
    expand_recursively: bool,
) -> Result<MacroExpansion, GetMacroExpansionError> {
    todo!()
}

fn reformat_macro_expansion(
    db: &RoverDb,
    macro_to_expand: &AnyRsPossibleMacroCall,
    expansion: &MacroExpansion,
) -> MacroExpansion {
    todo!()
}

/// The text of the elements of `expansion`, one element per line.
fn macro_expansion_view_text(db: &RoverDb, expansion: &MacroExpansion) -> String {
    todo!()
}
