//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveCastFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsCastExpr;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces an unnecessary cast with the cast expression.
#[derive(Debug, Clone)]
pub struct RemoveCastFix {
    element: PsiNode<RsCastExpr>,
    fix_text: String,
}

impl RemoveCastFix {
    pub fn new(db: &RoverDb, element: PsiNode<RsCastExpr>) -> RemoveCastFix {
        let fix_text = RemoveCastFix::fix_text(db, &element);
        RemoveCastFix { element, fix_text }
    }

    /// "Remove `as <type>`".
    fn fix_text(db: &RoverDb, element: &PsiNode<RsCastExpr>) -> String {
        let type_text = element
            .try_syntax_node(db)
            .and_then(|cast| cast.type_reference())
            .map(|type_reference| type_reference.syntax().text())
            .unwrap_or_default();
        RsBundle::message("intention.name.remove.as", &[&type_text])
    }
}

impl RsQuickFixBase for RemoveCastFix {
    type Element = PsiNode<RsCastExpr>;

    fn element(&self) -> &PsiNode<RsCastExpr> {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.remove.unnecessary.cast", &[])
    }

    fn text(&self) -> String {
        self.fix_text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsCastExpr>) {
        let Some(expr) = element
            .try_syntax_node(ctx.db)
            .and_then(|cast| cast.expr())
        else {
            return;
        };
        let mut editor = SyntaxEditor::new(element.syntax(ctx.db));
        editor.replace(element.syntax(ctx.db), expr.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot remove the cast: {error}");
        }
    }
}
