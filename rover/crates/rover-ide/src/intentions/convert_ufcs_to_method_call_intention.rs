//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ConvertUFCSToMethodCallIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsCallExpr, RsExpr, RsFunction};
use rover_syntax::red::{SyntaxNode, SyntaxToken};

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Converts a call in the universal function call syntax, `Type::foo(&a, b)`, into a method call
/// `a.foo(b)`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ConvertUFCSToMethodCallIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConvertUFCSToMethodCallIntentionContext {
    pub call_expr: PsiNode<RsCallExpr>,
    pub function: PsiNode<RsFunction>,
}

impl RsElementBaseIntentionAction for ConvertUFCSToMethodCallIntention {
    type Ctx = ConvertUFCSToMethodCallIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.convert.to.method.call", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<ConvertUFCSToMethodCallIntentionContext> {
        todo!()
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: ConvertUFCSToMethodCallIntentionContext,
    ) {
        todo!()
    }
}

/// The method call `self_argument.name(rest_arguments)`, with the receiver parenthesized if
/// needed. `None` if it cannot be created.
fn create_method_call(
    db: &RoverDb,
    function: &PsiNode<RsFunction>,
    self_argument: &PsiNode<RsExpr>,
    name: &str,
    rest_arguments: &[PsiNode<RsExpr>],
) -> Option<SyntaxNode> {
    todo!()
}

/// The receiver of the method call: `self_argument` without the leading `&`/`&mut` if the
/// method takes `self` by reference.
fn normalize_self(
    db: &RoverDb,
    self_argument: &PsiNode<RsExpr>,
    function: &PsiNode<RsFunction>,
) -> PsiNode<RsExpr> {
    todo!()
}
