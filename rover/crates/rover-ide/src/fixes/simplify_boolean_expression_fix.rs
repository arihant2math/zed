//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/SimplifyBooleanExpressionFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsExpr;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::utils::boolean_expr_simplifier::BooleanExprSimplifier;
use crate::utils::expr_utils::ExprUtilsRsExprExt;

/// Simplifies a pure boolean expression.
#[derive(Debug, Clone)]
pub struct SimplifyBooleanExpressionFix {
    expr: PsiNode<RsExpr>,
}

impl SimplifyBooleanExpressionFix {
    pub fn new(expr: PsiNode<RsExpr>) -> SimplifyBooleanExpressionFix {
        SimplifyBooleanExpressionFix { expr }
    }
}

impl RsQuickFixBase for SimplifyBooleanExpressionFix {
    type Element = PsiNode<RsExpr>;

    fn element(&self) -> &PsiNode<RsExpr> {
        &self.expr
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.simplify.boolean.expression", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsExpr>) {
        let db = ctx.db;
        if element.is_pure(db) != Some(true)
            || !BooleanExprSimplifier::can_be_simplified(db, element)
        {
            return;
        }
        let Some(simplified) = BooleanExprSimplifier::new(db).simplify(element) else {
            return;
        };
        let old = element.syntax(db);
        let mut editor = SyntaxEditor::new(old.root());
        editor.replace(old, simplified.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot simplify the boolean expression: {error}");
        }
    }
}
