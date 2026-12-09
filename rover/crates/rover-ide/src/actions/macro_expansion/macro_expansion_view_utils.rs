//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/macroExpansion/MacroExpansionViewUtils.kt

use rover_base::bundle::RsBundle;
use rover_core::macros::errors::GetMacroExpansionError;
use rover_core::macros::{
    MacroExpansion, MacroExpansionRsPossibleMacroCallExt, get_expansion_from_expanded_file,
    parse_expanded_text_with_context,
};
use rover_core::psi::element::PsiElement;
use rover_core::psi::ext::{
    AnyRsPossibleMacroCall, RsPossibleMacroCall, RsPossibleMacroCallExt, RsPossibleMacroCallKind,
};
use rover_core::psi::rs_proc_macro_psi_util::RsProcMacroPsiUtil;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;

use crate::formatter::{
    CodeStyleSettings, RsFormattingModelBuilder, settings::RsCodeStyleSettings,
};
use crate::framework::editor::Editor;
use crate::framework::{CommonCodeStyleSettings, format_file};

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
    _editor: &Editor,
    expansion_details: &MacroExpansionViewDetails,
) -> Option<MacroExpansionView> {
    if expansion_details.expansion.elements().is_empty() {
        return None;
    }

    let formatted_expansion = reformat_macro_expansion(
        db,
        &expansion_details.macro_to_expand,
        &expansion_details.expansion,
    );

    Some(MacroExpansionView {
        title: expansion_details.title.clone(),
        text: macro_expansion_view_text(db, &formatted_expansion),
    })
}

fn expand_macro_for_view(
    db: &RoverDb,
    macro_to_expand: &AnyRsPossibleMacroCall,
    expand_recursively: bool,
) -> Result<MacroExpansionViewDetails, GetMacroExpansionError> {
    let expansion = get_macro_expansions(db, macro_to_expand, expand_recursively)?;
    Ok(MacroExpansionViewDetails {
        macro_to_expand: macro_to_expand.clone(),
        title: get_macro_expansion_view_title(db, macro_to_expand, expand_recursively),
        expansion,
    })
}

fn get_macro_expansion_view_title(
    db: &RoverDb,
    macro_to_expand: &AnyRsPossibleMacroCall,
    expand_recursively: bool,
) -> String {
    let path = macro_to_expand.path(db).map(|path| path.text(db));
    let name = match macro_to_expand.possible_macro_call_kind() {
        RsPossibleMacroCallKind::MacroCall(_) => {
            RsBundle::message("popup.title.macro", &[&path.as_deref().unwrap_or("")])
        }
        RsPossibleMacroCallKind::MetaItem(meta) => {
            let path = path.as_deref().unwrap_or("null");
            if RsProcMacroPsiUtil::can_be_custom_derive(db, &meta) {
                format!("#[derive({path})]")
            } else {
                format!("#[{path}]")
            }
        }
    };
    let key = if expand_recursively {
        "popup.title.recursive.expansion"
    } else {
        "popup.title.first.level.expansion"
    };
    RsBundle::message(key, &[&name])
}

fn get_macro_expansions(
    db: &RoverDb,
    macro_to_expand: &AnyRsPossibleMacroCall,
    expand_recursively: bool,
) -> Result<MacroExpansion, GetMacroExpansionError> {
    macro_to_expand.expansion_result(db)?;

    let depth_limit = if expand_recursively { u32::MAX } else { 1 };
    let expansion_text =
        macro_to_expand
            .expand_macros_recursively(db, depth_limit, true, &|db, call| call.expansion(db));

    let context = macro_to_expand.expansion_context(db);
    parse_expanded_text_with_context(db, context, &RsPsiFactory::new(), &expansion_text).ok_or(
        GetMacroExpansionError::MemExpParsingError {
            expansion_text,
            context,
        },
    )
}

fn reformat_macro_expansion(
    db: &RoverDb,
    macro_to_expand: &AnyRsPossibleMacroCall,
    expansion: &MacroExpansion,
) -> MacroExpansion {
    let text = expansion.file.text(db);
    let formatted = format_text(db, &text);
    let file = RsPsiFactory::new().create_file(&formatted);

    let context = macro_to_expand.expansion_context(db);
    get_expansion_from_expanded_file(db, context, &file).unwrap_or_else(|| {
        tracing::error!("Can't recover macro expansion after reformat");
        expansion.clone()
    })
}

fn format_text(db: &RoverDb, text: &str) -> String {
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let file = RsPsiFactory::new().create_file(text);
    let root = RsFormattingModelBuilder.create_model(file.syntax_node(db).syntax(), &settings);
    format_file(root.as_ref(), text, settings.common_settings()).apply(text)
}

/// The text of the elements of `expansion`, one element per line.
fn macro_expansion_view_text(db: &RoverDb, expansion: &MacroExpansion) -> String {
    expansion
        .elements()
        .iter()
        .map(|element| element.text(db))
        .collect::<Vec<_>>()
        .join("\n")
}
