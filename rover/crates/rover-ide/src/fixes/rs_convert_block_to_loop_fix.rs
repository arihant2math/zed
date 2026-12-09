//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RsConvertBlockToLoopFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::RsNamedElement;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsBlockExpr;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Turns a labeled block into a labeled `loop`.
#[derive(Debug, Clone)]
pub struct RsConvertBlockToLoopFix {
    element: PsiNode<RsBlockExpr>,
}

impl RsConvertBlockToLoopFix {
    pub fn new(element: PsiNode<RsBlockExpr>) -> RsConvertBlockToLoopFix {
        RsConvertBlockToLoopFix { element }
    }
}

impl RsQuickFixBase for RsConvertBlockToLoopFix {
    type Element = PsiNode<RsBlockExpr>;

    fn element(&self) -> &PsiNode<RsBlockExpr> {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.convert.to.loop", &[])
    }

    fn text(&self) -> String {
        self.family_name()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsBlockExpr>) {
        let db = ctx.db;
        let block_expr = element.syntax_node(db);
        let Some(label_name) = block_expr
            .label_decl()
            .and_then(|label_decl| PsiNode::new(label_decl).name(db))
        else {
            return;
        };
        let Some(block) = block_expr.block() else {
            return;
        };
        let loop_expr =
            RsPsiFactory::new().create_loop(&block.syntax().text(), Some(label_name.as_str()));
        let mut editor = SyntaxEditor::new(block_expr.syntax().root());
        editor.replace(block_expr.syntax().clone(), loop_expr.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot convert the block to a loop: {error}");
        }
    }
}
