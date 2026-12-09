//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddAttrParenthesesFix.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextSize;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsMetaItem;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces an attribute `attr` with `attr()` and puts the caret between the parentheses.
#[derive(Debug, Clone)]
pub struct AddAttrParenthesesFix {
    element: PsiNode<RsMetaItem>,
    attr_name: String,
}

impl AddAttrParenthesesFix {
    pub fn new(element: PsiNode<RsMetaItem>, attr_name: String) -> AddAttrParenthesesFix {
        AddAttrParenthesesFix { element, attr_name }
    }
}

impl RsQuickFixBase for AddAttrParenthesesFix {
    type Element = PsiNode<RsMetaItem>;

    fn element(&self) -> &PsiNode<RsMetaItem> {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.add.parentheses", &[])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.parentheses.to", &[&self.attr_name])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsMetaItem>) {
        let db = ctx.db;
        let Some(new_item) = RsPsiFactory::new()
            .create_outer_attr(&format!("{}()", self.attr_name))
            .meta_item()
        else {
            return;
        };
        let element = element.syntax_node(db);
        let mut editor = SyntaxEditor::new(element.syntax().clone());
        editor.replace(element.syntax().clone(), new_item.syntax().clone());
        let Some(file_id) = element.syntax().file_id() else {
            return;
        };
        let has_editor = ctx.editor.is_some();
        let result = ctx
            .add_syntax_edit(editor)
            .and_then(|()| if has_editor { ctx.commit() } else { Ok(()) });
        if let Err(error) = result {
            tracing::error!("cannot add parentheses to `{}`: {error}", self.attr_name);
            return;
        }

        // Place caret between parentheses, so the user can immediately start typing
        let lparen = element.syntax().text_range().start() + TextSize::of(&self.attr_name);
        if let Some(editor) = ctx.editor()
            && editor.file_id() == file_id
        {
            editor.move_caret_to_offset(lparen + TextSize::new(1));
        }
    }
}
