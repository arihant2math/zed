//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ConvertClosureToFunctionIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsLambdaExpr, RsLetDecl};
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Converts `let f = |x: i32| x + 1;` into a local function `fn f(x: i32) -> i32 { x + 1 }`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ConvertClosureToFunctionIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConvertClosureToFunctionIntentionContext {
    pub let_decl: PsiNode<RsLetDecl>,
    pub lambda: PsiNode<RsLambdaExpr>,
}

impl RsElementBaseIntentionAction for ConvertClosureToFunctionIntention {
    type Ctx = ConvertClosureToFunctionIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.convert.closure.to.function", &[])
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
    ) -> Option<ConvertClosureToFunctionIntentionContext> {
        todo!()
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: ConvertClosureToFunctionIntentionContext,
    ) {
        todo!()
    }
}

impl ConvertClosureToFunctionIntention {
    /// The `_` patterns and `_` types in the parameters of `replaced` the user should fill in.
    fn find_placeholders(db: &RoverDb, replaced: &PsiNode<RsFunction>) -> Vec<SyntaxElement> {
        todo!()
    }
}
