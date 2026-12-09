//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddCurlyBracesIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPath, RsUseSpeck};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Wraps the last segment of a use item in curly braces: `use std::mem;` becomes
/// `use std::{mem};`.
#[derive(Debug, Clone, Copy, Default)]
pub struct AddCurlyBracesIntention;

#[derive(Debug, Clone)]
pub struct AddCurlyBracesIntentionContext {
    pub use_speck: PsiNode<RsUseSpeck>,
    pub path: PsiNode<RsPath>,
    pub semicolon: SyntaxToken,
}

impl RsElementBaseIntentionAction for AddCurlyBracesIntention {
    type Ctx = AddCurlyBracesIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.curly.braces", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AddCurlyBracesIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AddCurlyBracesIntentionContext) {
        todo!()
    }
}
