//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/addFmtStringArgument/AddFmtStringArgumentIntention.kt

use parking_lot::Mutex;
use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_code_fragment::RsCodeFragment;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsLitExpr, RsMacroCall};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside, RsElementBaseIntentionAction};
use crate::framework::editor::Editor;

const FORMAT_MACROS: &[&str] = &[
    "format",
    "write",
    "writeln",
    "print",
    "println",
    "eprint",
    "eprintln",
    "format_args",
];

/// The text of the expression code fragment the intention starts with; tests set it to the
/// argument they want to add, since they have no popup to type it into.
pub static CODE_FRAGMENT_TEXT: Mutex<String> = Mutex::new(String::new());

#[derive(Debug, Clone, Copy, Default)]
pub struct AddFmtStringArgumentIntention;

#[derive(Debug, Clone)]
pub struct Context {
    pub literal: PsiNode<RsLitExpr>,
    pub macro_call: PsiNode<RsMacroCall>,
}

impl RsElementBaseIntentionAction for AddFmtStringArgumentIntention {
    type Ctx = Context;

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.format.string.argument", &[])
    }

    fn family_name(&self) -> String {
        RsElementBaseIntentionAction::text(self)
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroExpansion
    }

    fn function_like_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroExpansion
    }

    fn starts_in_write_action(&self) -> bool {
        false
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<Context> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: Context) {
        todo!()
    }
}

impl AddFmtStringArgumentIntention {
    fn add_fmt_string_argument(
        &self,
        ctx: &mut ActionContext<'_>,
        context: &Context,
        code_fragment: &RsCodeFragment,
        caret_offset_in_literal: usize,
        placeholder_number: usize,
    ) {
        todo!()
    }
}
