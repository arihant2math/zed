//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/UnwrapConstructorIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsCallExpr, RsExpr};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Replaces a call of an enum variant or tuple struct constructor with its single argument:
/// `Some(x)` becomes `x`.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnwrapConstructorIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UnwrapConstructorIntentionContext {
    pub call: PsiNode<RsCallExpr>,
    pub argument: PsiNode<RsExpr>,
    /// The text of the intention, which mentions the constructor.
    pub text: String,
}

impl RsElementBaseIntentionAction for UnwrapConstructorIntention {
    type Ctx = UnwrapConstructorIntentionContext;

    fn text(&self) -> String {
        String::new()
    }

    fn family_name(&self) -> String {
        RsBundle::message(
            "intention.family.name.unwrap.enum.or.tuple.struct.constructor.from.expression",
            &[],
        )
    }

    fn text_for(&self, ctx: &UnwrapConstructorIntentionContext) -> String {
        ctx.text.clone()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<UnwrapConstructorIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: UnwrapConstructorIntentionContext) {
        todo!()
    }
}
