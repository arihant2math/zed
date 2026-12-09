//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RsAddLabelFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::{AnyRsLabelReferenceOwner, RsLabelReferenceOwner};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsWhileExpr;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Labels the enclosing `while` loop `'a` and makes a `break` or `continue` refer to it.
#[derive(Debug, Clone)]
pub struct RsAddLabelFix {
    element: AnyRsLabelReferenceOwner,
}

impl RsAddLabelFix {
    pub fn new(element: AnyRsLabelReferenceOwner) -> RsAddLabelFix {
        RsAddLabelFix { element }
    }
}

impl RsQuickFixBase for RsAddLabelFix {
    type Element = AnyRsLabelReferenceOwner;

    fn element(&self) -> &AnyRsLabelReferenceOwner {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.add.label", &[])
    }

    fn text(&self) -> String {
        self.family_name()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsLabelReferenceOwner) {
        let db = ctx.db;
        if ctx.editor.is_none() {
            return;
        }
        let Some(while_expr) = element.ancestor_strict::<PsiNode<RsWhileExpr>>(db) else {
            return;
        };
        let while_syntax = while_expr.syntax(db);
        let Some(first_child) = while_syntax.first_child_or_token() else {
            return;
        };
        let factory = RsPsiFactory::new();
        let mut editor = SyntaxEditor::new(while_syntax.root());
        editor.insert_all_before(
            first_child,
            vec![
                factory
                    .create_label_declaration("a")
                    .syntax()
                    .clone()
                    .into(),
                factory.create_whitespace(" ").into(),
            ],
        );
        editor.insert_all_after(
            element.operator(db),
            vec![
                factory.create_whitespace(" ").into(),
                factory.create_label("a").syntax().clone().into(),
            ],
        );
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot add a label: {error}");
        }
    }
}
