//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ChangeTryMacroToTryOperator.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::RsMacroCallExt;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::generated::nodes::{RsExpr, RsMacroCall};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces `try!(expr)` with `expr?`.
#[derive(Debug, Clone)]
pub struct ChangeTryMacroToTryOperator {
    element: PsiNode<RsMacroCall>,
}

impl ChangeTryMacroToTryOperator {
    pub fn new(element: PsiNode<RsMacroCall>) -> ChangeTryMacroToTryOperator {
        ChangeTryMacroToTryOperator { element }
    }
}

impl RsQuickFixBase for ChangeTryMacroToTryOperator {
    type Element = PsiNode<RsMacroCall>;

    fn element(&self) -> &PsiNode<RsMacroCall> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.change.try.to", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsMacroCall>) {
        let db = ctx.db;
        let factory = RsPsiFactory::new();
        let Some(body) = element.macro_body(db) else {
            return;
        };
        let Some(expr) = factory.try_create_expression(&body) else {
            return;
        };
        let try_expr = PsiNode::new(RsExpr::TryExpr(factory.create_try_expression(&expr)));
        let mut editor = SyntaxEditor::new(element.syntax(db));
        element.replace_with_expr(db, &mut editor, &try_expr);
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot change `try!` to `?`: {error}");
        }
    }
}
