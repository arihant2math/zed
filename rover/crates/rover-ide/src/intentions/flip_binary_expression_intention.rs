//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/FlipBinaryExpressionIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsBinaryExpr;
use rover_syntax::red::SyntaxToken;
use rover_syntax::token_set::TokenSet;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Swaps the operands of a binary expression, flipping comparison operators: `a < b` becomes
/// `b > a`.
#[derive(Debug, Clone, Copy, Default)]
pub struct FlipBinaryExpressionIntention;

impl FlipBinaryExpressionIntention {
    pub const COMMUNICATIVE_OPERATORS: TokenSet = TokenSet::new(&[
        SyntaxKind::PLUS.raw(),
        SyntaxKind::MUL.raw(),
        SyntaxKind::AND.raw(),
        SyntaxKind::OR.raw(),
        SyntaxKind::XOR.raw(),
        SyntaxKind::EQEQ.raw(),
        SyntaxKind::EXCLEQ.raw(),
    ]);

    pub const CHANGE_SEMANTICS_OPERATORS: TokenSet = TokenSet::new(&[
        SyntaxKind::MINUS.raw(),
        SyntaxKind::DIV.raw(),
        SyntaxKind::REM.raw(),
        SyntaxKind::ANDAND.raw(),
        SyntaxKind::OROR.raw(),
        SyntaxKind::GTGT.raw(),
        SyntaxKind::LTLT.raw(),
    ]);

    pub const COMPARISON_OPERATORS: TokenSet = TokenSet::new(&[
        SyntaxKind::GT.raw(),
        SyntaxKind::GTEQ.raw(),
        SyntaxKind::LT.raw(),
        SyntaxKind::LTEQ.raw(),
    ]);

    /// The operator that compares the swapped operands the same way as `op`.
    pub fn flipped_op(op: &str) -> &str {
        match op {
            ">" => "<",
            ">=" => "<=",
            "<" => ">",
            "<=" => ">=",
            _ => op,
        }
    }
}

impl RsElementBaseIntentionAction for FlipBinaryExpressionIntention {
    type Ctx = PsiNode<RsBinaryExpr>;

    fn text(&self) -> String {
        RsBundle::message("intention.name.flip.binary.expression", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    /// Mentions the operator and whether flipping changes semantics.
    fn text_for(&self, ctx: &PsiNode<RsBinaryExpr>) -> String {
        todo!()
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<PsiNode<RsBinaryExpr>> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: PsiNode<RsBinaryExpr>) {
        todo!()
    }
}
