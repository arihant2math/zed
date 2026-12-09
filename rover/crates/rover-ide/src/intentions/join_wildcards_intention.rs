//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/JoinWildcardsIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPatWild;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Replaces successive `_` patterns in a tuple, tuple struct or slice pattern with `..`.
#[derive(Debug, Clone, Copy, Default)]
pub struct JoinWildcardsIntention;

impl RsElementBaseIntentionAction for JoinWildcardsIntention {
    type Ctx = Vec<PsiNode<RsPatWild>>;

    fn text(&self) -> String {
        self.family_name()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.replace.successive.with", &[])
    }

    fn text_for(&self, ctx: &Vec<PsiNode<RsPatWild>>) -> String {
        if ctx.len() == 1 {
            RsBundle::message("intention.name.replace.with", &[])
        } else {
            self.family_name()
        }
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<Vec<PsiNode<RsPatWild>>> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: Vec<PsiNode<RsPatWild>>) {
        todo!()
    }
}
