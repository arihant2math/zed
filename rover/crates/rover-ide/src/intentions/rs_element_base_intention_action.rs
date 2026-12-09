//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/RsElementBaseIntentionAction.kt

use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;

pub use crate::framework::action::RsElementBaseIntentionAction;

/// Whether `intention` is available at `element`, the leaf at the caret.
///
/// Inside a macro call the intention looks at the single element of the macro expansion the leaf
/// maps to, unless its macro handling strategy asks for the macro call itself; the check then
/// runs against a fake editor over the expansion, with the caret mapped into it.
pub fn is_intention_available<T: RsElementBaseIntentionAction>(
    db: &RoverDb,
    intention: &T,
    editor: &Editor,
    element: &SyntaxToken,
) -> bool {
    todo!()
}

/// Applies `intention` at `element`, the leaf at the caret, inside a copy of the macro expansion
/// if the intention works on macro expansions and the leaf belongs to a macro call.
pub fn invoke_intention<T: RsElementBaseIntentionAction>(
    intention: &T,
    ctx: &mut ActionContext<'_>,
    element: &SyntaxToken,
) {
    todo!()
}

/// The element the intention works on: `element` itself if it is not inside a macro call or the
/// intention handles macro calls itself, otherwise the single element it expands to (`None` if
/// there are several or none, e.g. if the expansion failed).
fn find_target_element<T: RsElementBaseIntentionAction>(
    db: &RoverDb,
    intention: &T,
    element: &SyntaxToken,
) -> Option<SyntaxToken> {
    todo!()
}

fn invoke_inner<T: RsElementBaseIntentionAction>(
    intention: &T,
    ctx: &mut ActionContext<'_>,
    element: &SyntaxToken,
) {
    todo!()
}

fn invoke_inside_macro_expansion<T: RsElementBaseIntentionAction>(
    intention: &T,
    ctx: &mut ActionContext<'_>,
    original_file: &RsFileBase,
    expanded_element: &SyntaxToken,
) {
    todo!()
}
