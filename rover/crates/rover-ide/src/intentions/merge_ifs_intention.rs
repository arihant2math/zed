//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/MergeIfsIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBlock, RsExpr};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Merges an `if` whose body is just another `if` into one: `if a { if b { ... } }` becomes
/// `if a && b { ... }`.
#[derive(Debug, Clone, Copy, Default)]
pub struct MergeIfsIntention;

#[derive(Debug, Clone)]
pub struct MergeIfsIntentionContext {
    pub if_expr_block: PsiNode<RsBlock>,
    pub nested_if_expr_block: Option<PsiNode<RsBlock>>,
    pub if_condition: PsiNode<RsExpr>,
    pub nested_if_condition: PsiNode<RsExpr>,
}

impl RsElementBaseIntentionAction for MergeIfsIntention {
    type Ctx = MergeIfsIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.merge.with.nested.if.expression", &[])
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
    ) -> Option<MergeIfsIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: MergeIfsIntentionContext) {
        todo!()
    }
}

impl MergeIfsIntention {
    fn create_conjunction(
        db: &RoverDb,
        expr1: &PsiNode<RsExpr>,
        expr2: &PsiNode<RsExpr>,
    ) -> RsExpr {
        todo!()
    }

    /// The text of `expr` as an operand of `&&`, parenthesized if it is an `||` expression.
    fn get_text_for_conjunction_operand(db: &RoverDb, expr: &PsiNode<RsExpr>) -> String {
        todo!()
    }
}
