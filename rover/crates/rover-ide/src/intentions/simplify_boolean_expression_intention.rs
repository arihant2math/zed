//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/SimplifyBooleanExpressionIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsExpr;
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiModificationUtil;
use crate::utils::boolean_expr_simplifier::BooleanExprSimplifier;

/// Simplifies the outermost boolean expression at the caret that can be simplified.
#[derive(Debug, Clone, Copy, Default)]
pub struct SimplifyBooleanExpressionIntention;

impl RsElementBaseIntentionAction for SimplifyBooleanExpressionIntention {
    type Ctx = PsiNode<RsExpr>;

    fn text(&self) -> String {
        RsBundle::message("intention.name.simplify.boolean.expression", &[])
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.simplify.boolean.expression", &[])
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<PsiNode<RsExpr>> {
        let innermost = element.parent_ancestors().find_map(RsExpr::cast)?;
        let candidate = innermost
            .syntax()
            .ancestors()
            .map_while(RsExpr::cast)
            .map(PsiNode::new)
            .filter(|expr| BooleanExprSimplifier::can_be_simplified(db, expr))
            .last()?;
        PsiModificationUtil::can_replace(db, &candidate.syntax(db).into()).then_some(candidate)
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: PsiNode<RsExpr>) {
        let db = ctx.db;
        let Some(simplified) = BooleanExprSimplifier::new(db).simplify(&applicable) else {
            return;
        };
        let old = applicable.syntax(db);
        let mut editor = SyntaxEditor::new(old.root());
        editor.replace(old, simplified.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot simplify the boolean expression: {error}");
        }
    }
}
