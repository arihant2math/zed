//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ReplaceIncDecOperatorFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExpr, RsExprStmt, RsUnaryExpr};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces `a++`, `++a`, `a--` and `--a` statements with `a += 1` or `a -= 1`.
#[derive(Debug, Clone)]
pub struct ReplaceIncDecOperatorFix {
    operator: SyntaxElement,
    replacement: &'static str,
}

impl ReplaceIncDecOperatorFix {
    /// The fix for `operator`, an increment, a decrement or a minus, if it is the operator of an
    /// expression statement without attributes.
    pub fn create(_db: &RoverDb, operator: &SyntaxElement) -> Option<ReplaceIncDecOperatorFix> {
        let kind = operator.kind();
        let is_inc = kind == SyntaxKind::INC.raw();
        let is_dec = kind == SyntaxKind::DEC.raw();
        if !is_inc && !is_dec && kind != SyntaxKind::MINUS.raw() {
            return None;
        }

        let parent = operator.parent().and_then(RsExpr::cast)?;
        let is_applicable = match &parent {
            RsExpr::PrefixIncExpr(parent) => is_inc && parent.expr().is_some(),
            RsExpr::PostfixIncExpr(_) => is_inc,
            RsExpr::PostfixDecExpr(_) => is_dec,
            RsExpr::UnaryExpr(parent) => {
                is_negation(Some(parent.syntax()))
                    && is_negation(parent.expr().as_ref().map(AstNode::syntax))
            }
            _ => false,
        };
        if !is_applicable {
            return None;
        }

        let statement = parent.syntax().parent().and_then(RsExprStmt::cast)?;
        if statement.outer_attr_list().next().is_some() {
            return None;
        }

        let replacement = if is_inc {
            "+= 1"
        } else if is_dec || is_negation(Some(parent.syntax())) {
            "-= 1"
        } else {
            return None;
        };

        Some(ReplaceIncDecOperatorFix {
            operator: operator.clone(),
            replacement,
        })
    }
}

impl RsQuickFixBase for ReplaceIncDecOperatorFix {
    type Element = SyntaxElement;

    fn element(&self) -> &SyntaxElement {
        &self.operator
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message(
            "intention.name.replace.inc.dec.operator",
            &[&self.replacement],
        )
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &SyntaxElement) {
        let Some(parent) = element.parent() else {
            return;
        };
        let subexpr = match RsExpr::cast(parent.clone()) {
            Some(RsExpr::PrefixIncExpr(expr)) => expr.expr(),
            Some(RsExpr::PostfixIncExpr(expr)) => expr.expr(),
            Some(RsExpr::PostfixDecExpr(expr)) => expr.expr(),
            Some(RsExpr::UnaryExpr(expr)) => match expr.expr() {
                Some(RsExpr::UnaryExpr(inner)) => inner.expr(),
                _ => None,
            },
            _ => None,
        };
        let Some(subexpr) = subexpr else {
            return;
        };
        let Some(new_expr) = RsPsiFactory::new().try_create_expression(&format!(
            "{} {}",
            subexpr.syntax().text(),
            self.replacement
        )) else {
            return;
        };
        let mut editor = SyntaxEditor::new(parent.clone());
        editor.replace(parent, new_expr.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot replace the increment or decrement operator: {error}");
        }
    }
}

/// Whether `element` is a unary minus expression.
fn is_negation(element: Option<&SyntaxNode>) -> bool {
    element
        .and_then(|element| RsUnaryExpr::cast(element.clone()))
        .is_some_and(|unary| unary.minus().is_some())
}
