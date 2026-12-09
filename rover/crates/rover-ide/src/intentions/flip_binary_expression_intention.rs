//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/FlipBinaryExpressionIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::RsExprRsBinaryExprExt;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsBinaryExpr;
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::RS_BINARY_OPS;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiModificationUtil;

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
        ctx.as_ast()
            .and_then(operator_token)
            .and_then(|operator| intention_text(&operator))
            .unwrap_or_else(|| self.text())
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<PsiNode<RsBinaryExpr>> {
        let binary_expr = element.parent_ancestors().find_map(RsBinaryExpr::cast)?;
        let binary_op = binary_expr.binary_op()?;
        if element.parent()? != *binary_op.syntax() {
            return None;
        }
        binary_expr.expr_list().nth(1)?;
        if !PsiModificationUtil::can_replace(db, &SyntaxElement::Node(binary_expr.syntax().clone()))
        {
            return None;
        }
        intention_text(&operator_token(&binary_expr)?)?;
        Some(PsiNode::new(binary_expr))
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: PsiNode<RsBinaryExpr>) {
        let db = ctx.db;
        let Some(right) = applicable.right(db).map(|right| right.text(db)) else {
            return;
        };
        let left = applicable
            .left(db)
            .map(|left| left.text(db))
            .unwrap_or_default();
        let op = Self::flipped_op(applicable.operator(db).text()).to_owned();
        let Some(flipped) =
            RsPsiFactory::new().try_create_expression(&format!("{right} {op} {left}"))
        else {
            tracing::error!(
                "cannot flip the binary expression `{}`",
                applicable.text(db)
            );
            return;
        };
        let old = applicable.syntax(db);
        let mut editor = SyntaxEditor::new(old.clone());
        editor.replace(old, flipped.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot flip the binary expression: {error}");
        }
    }
}

/// The operator token of `binary_expr`.
fn operator_token(binary_expr: &RsBinaryExpr) -> Option<SyntaxToken> {
    binary_expr
        .binary_op()?
        .syntax()
        .children_with_tokens()
        .find_map(|child| {
            child
                .into_token()
                .filter(|token| RS_BINARY_OPS.contains(token.kind()))
        })
}

/// The text of the intention for the operator, `None` if the operator cannot be flipped.
fn intention_text(operator: &SyntaxToken) -> Option<String> {
    let op_text = operator.text();
    let kind = operator.kind();
    if FlipBinaryExpressionIntention::COMMUNICATIVE_OPERATORS.contains(kind) {
        Some(RsBundle::message("intention.name.flip", &[&op_text]))
    } else if FlipBinaryExpressionIntention::CHANGE_SEMANTICS_OPERATORS.contains(kind) {
        Some(RsBundle::message(
            "intention.name.flip.changes.semantics",
            &[&op_text],
        ))
    } else if FlipBinaryExpressionIntention::COMPARISON_OPERATORS.contains(kind) {
        Some(RsBundle::message(
            "intention.name.flip.to",
            &[
                &op_text,
                &FlipBinaryExpressionIntention::flipped_op(op_text),
            ],
        ))
    } else {
        None
    }
}
