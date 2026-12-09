//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveSemicolonFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_syntax::generated::nodes::RsExprStmt;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Removes the semicolon of an expression statement.
#[derive(Debug, Clone)]
pub struct RemoveSemicolonFix {
    element: PsiNode<RsExprStmt>,
}

impl RemoveSemicolonFix {
    pub fn new(element: PsiNode<RsExprStmt>) -> RemoveSemicolonFix {
        RemoveSemicolonFix { element }
    }
}

impl RsQuickFixBase for RemoveSemicolonFix {
    type Element = PsiNode<RsExprStmt>;

    fn element(&self) -> &PsiNode<RsExprStmt> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove.semicolon", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsExprStmt>) {
        let db = ctx.db;
        let Some(semicolon) = element.syntax_node(db).semicolon() else {
            return;
        };
        let mut editor = SyntaxEditor::new(element.syntax(db));
        editor.delete(semicolon);
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot remove the semicolon: {error}");
        }
    }
}
