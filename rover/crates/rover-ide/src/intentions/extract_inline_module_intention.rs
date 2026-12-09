//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ExtractInlineModuleIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::openapiext::Testmark;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsModItem;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Moves the contents of an inline module `mod foo { ... }` into the file of the module and
/// replaces it with the declaration `mod foo;`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ExtractInlineModuleIntention;

impl RsElementBaseIntentionAction for ExtractInlineModuleIntention {
    type Ctx = PsiNode<RsModItem>;

    fn text(&self) -> String {
        RsBundle::message("intention.name.extract.inline.module", &[])
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.extract.inline.module.structure", &[])
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<PsiNode<RsModItem>> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: PsiNode<RsModItem>) {
        todo!()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Testmarks;

impl Testmarks {
    pub const COPY_ATTRS: Testmark = Testmark::new("ExtractInlineModuleIntention.CopyAttrs");
}
