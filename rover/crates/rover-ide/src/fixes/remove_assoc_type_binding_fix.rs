//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveAssocTypeBindingFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::RsElementExt;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Removes an associated type binding, and the generic argument list if it becomes empty.
#[derive(Debug, Clone)]
pub struct RemoveAssocTypeBindingFix {
    binding: PsiNode<RsNode>,
}

impl RemoveAssocTypeBindingFix {
    pub fn new(binding: PsiNode<RsNode>) -> RemoveAssocTypeBindingFix {
        RemoveAssocTypeBindingFix { binding }
    }
}

impl RsQuickFixBase for RemoveAssocTypeBindingFix {
    type Element = PsiNode<RsNode>;

    fn element(&self) -> &PsiNode<RsNode> {
        &self.binding
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove.redundant.associated.type", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsNode>) {
        let db = ctx.db;
        let binding = element.syntax(db);
        if binding.kind() != SyntaxKind::ASSOC_TYPE_BINDING.raw() {
            return;
        }
        let parent = binding
            .parent()
            .filter(|parent| parent.kind() == SyntaxKind::TYPE_ARGUMENT_LIST.raw());

        let mut editor = SyntaxEditor::new(binding.clone());
        element.delete_with_surrounding_comma_and_whitespace(db, &mut editor);

        if let Some(parent) = parent
            && parent.children().all(|child| child == binding)
        {
            editor.delete(parent);
        }
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot remove the associated type binding: {error}");
        }
    }
}
