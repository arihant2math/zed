//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveRedundantFunctionArgumentsFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{PsiElementSyntaxElementExt, RsElementExt};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsValueArgumentList;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Removes the arguments of a call beyond the first `expected_count`.
#[derive(Debug, Clone)]
pub struct RemoveRedundantFunctionArgumentsFix {
    element: PsiNode<RsValueArgumentList>,
    expected_count: usize,
}

impl RemoveRedundantFunctionArgumentsFix {
    pub fn new(
        element: PsiNode<RsValueArgumentList>,
        expected_count: usize,
    ) -> RemoveRedundantFunctionArgumentsFix {
        RemoveRedundantFunctionArgumentsFix {
            element,
            expected_count,
        }
    }
}

impl RsQuickFixBase for RemoveRedundantFunctionArgumentsFix {
    type Element = PsiNode<RsValueArgumentList>;

    fn element(&self) -> &PsiNode<RsValueArgumentList> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove.redundant.arguments", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsValueArgumentList>) {
        let db = ctx.db;
        let list = element.syntax_node(db);
        let extra_args: Vec<SyntaxNode> = list
            .expr_list()
            .skip(self.expected_count)
            .map(|arg| arg.syntax().clone())
            .collect();
        let mut editor = SyntaxEditor::new(list.syntax().clone());
        delete_run_with_surrounding_comma(db, &mut editor, &extra_args, true);
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot remove redundant arguments: {error}");
        }
    }
}

/// Deletes the consecutive list items `run` together with their commas and, if
/// `with_whitespace`, the whitespace around them, as if they were deleted one after another
/// from first to last: the comma before the run goes with the last item of the list.
pub(crate) fn delete_run_with_surrounding_comma(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    run: &[SyntaxNode],
    with_whitespace: bool,
) {
    let Some(first) = run.first() else {
        return;
    };
    for item in run {
        let psi = PsiNode::new(RsNode::from(item.clone()));
        if with_whitespace {
            psi.delete_with_surrounding_comma_and_whitespace(db, editor);
        } else {
            psi.delete_with_surrounding_comma(db, editor);
        }
        let has_following_comma = SyntaxElement::from(item.clone())
            .get_next_non_comment_sibling()
            .is_some_and(|next| next.kind() == SyntaxKind::COMMA.raw());
        if !has_following_comma
            && item != first
            && let Some(comma) = SyntaxElement::from(first.clone())
                .get_prev_non_comment_sibling()
                .filter(|prev| prev.kind() == SyntaxKind::COMMA.raw())
        {
            editor.delete(comma);
        }
    }
}
