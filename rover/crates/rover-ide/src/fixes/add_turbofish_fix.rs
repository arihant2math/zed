//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddTurbofishFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsBinaryExpr, RsExpr};
use rover_syntax::red::{SyntaxNode, SyntaxToken};

use crate::framework::action::{ActionContext, RsElementBaseIntentionAction};
use crate::framework::editor::Editor;

const TURBOFISH: &str = "::";

/// Turns a comparison chain that was meant to be a call with explicit type arguments,
/// `foo<i32>(x)`, into one: `foo::<i32>(x)`.
#[derive(Debug, Clone, Copy, Default)]
pub struct AddTurbofishFix;

/// The binary expression to fix and the offset in it to insert `::` at.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AddTurbofishFixContext {
    pub match_expr: PsiNode<RsBinaryExpr>,
    pub offset: usize,
}

impl AddTurbofishFix {
    /// The outermost binary expression around `element` whose left operand is not a binary
    /// expression other than a `>>`.
    fn resolve_match_expression(
        &self,
        db: &RoverDb,
        element: &SyntaxNode,
    ) -> Option<PsiNode<RsBinaryExpr>> {
        todo!()
    }

    /// The offset of `child` in `root`.
    fn inner_offset(&self, root: &SyntaxNode, child: &SyntaxNode) -> Option<usize> {
        todo!()
    }

    /// Finds the offset after the leftmost operand of `binary` such that the text between it
    /// and the call at the right end parses as type arguments.
    fn guess_context(
        &self,
        db: &RoverDb,
        binary: &PsiNode<RsBinaryExpr>,
    ) -> Option<AddTurbofishFixContext> {
        todo!()
    }

    /// The rightmost of `nodes` that is a call.
    fn right_boundary<'a>(&self, nodes: &'a [RsExpr]) -> Option<&'a RsExpr> {
        nodes.iter().rev().find(|it| self.is_call_expression(it))
    }

    /// Whether `candidate` parses as the type arguments of a call.
    fn is_type_argument_list(&self, candidate: &str) -> bool {
        self.create::<rover_syntax::generated::nodes::RsCallExpr>(&format!(
            "something{TURBOFISH}{candidate}()"
        ))
        .is_some()
    }

    /// The operands of the binary expression tree `expr`, from left to right.
    fn bfs_leafs(&self, expr: Option<RsExpr>) -> Vec<RsExpr> {
        todo!()
    }

    /// Whether `expr` is parenthesized or starts with a parenthesized expression.
    fn is_call_expression(&self, expr: &RsExpr) -> bool {
        todo!()
    }

    /// The first `T` in `text` as a statement of a function body.
    fn create<T: AstNode>(&self, text: &str) -> Option<T> {
        self.create_from_text(&format!("fn main() {{ {text}; }}"))
    }

    fn create_from_text<T: AstNode>(&self, code: &str) -> Option<T> {
        todo!()
    }
}

impl RsElementBaseIntentionAction for AddTurbofishFix {
    type Ctx = AddTurbofishFixContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.turbofish.operator", &[])
    }

    fn family_name(&self) -> String {
        RsElementBaseIntentionAction::text(self)
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AddTurbofishFixContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AddTurbofishFixContext) {
        todo!()
    }
}
