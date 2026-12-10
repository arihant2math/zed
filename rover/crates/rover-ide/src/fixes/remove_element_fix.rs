//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveElementFix.kt

use rover_base::bundle::RsBundle;
use rover_db::edit::PsiTransactionError;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::remove_generic_arguments::apply_and_reformat_changes;
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Deletes an element.
#[derive(Debug, Clone)]
pub struct RemoveElementFix {
    element: SyntaxElement,
    removing_element_name: String,
}

impl RemoveElementFix {
    pub fn new(element: SyntaxElement, removing_element_name: String) -> RemoveElementFix {
        RemoveElementFix {
            element,
            removing_element_name,
        }
    }

    /// The fix named after the text of `element` in backticks.
    pub fn with_element_text(element: SyntaxElement) -> RemoveElementFix {
        let removing_element_name = format!("`{element}`");
        RemoveElementFix::new(element, removing_element_name)
    }

    pub fn removing_element_name(&self) -> &str {
        &self.removing_element_name
    }
}

impl RsQuickFixBase for RemoveElementFix {
    type Element = SyntaxElement;

    fn element(&self) -> &SyntaxElement {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.remove", &[])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove", &[&self.removing_element_name])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &SyntaxElement) {
        let mut element = element.clone();
        while element.prev_sibling_or_token().is_none()
            && element.next_sibling_or_token().is_none()
            && let Some(parent) = element.parent()
            && parent.parent().is_some()
        {
            element = SyntaxElement::Node(parent);
        }
        let Some(parent) = element.parent() else {
            return;
        };
        let mut editor = SyntaxEditor::new(parent);
        if let Some(whitespace) = redundant_whitespace_after_removal(&element) {
            editor.delete(whitespace);
        }
        let is_first = element.prev_sibling_or_token().is_none();
        editor.delete(element);
        // Only the code inside the parent is reformatted, which has nothing left of the removed first element
        let result = if is_first {
            commit_edit(ctx, editor)
        } else {
            apply_and_reformat_changes(ctx, editor)
        };
        if let Err(error) = result {
            tracing::error!("cannot remove {}: {error}", self.removing_element_name);
        }
    }
}

fn commit_edit(
    ctx: &mut ActionContext<'_>,
    editor: SyntaxEditor,
) -> Result<(), PsiTransactionError> {
    let file_id = editor
        .root()
        .file_id()
        .ok_or(PsiTransactionError::DetachedTree)?;
    let edit = editor.finish()?.text_edit;
    ctx.transaction.add_file_edit(file_id, edit)?;
    ctx.commit()
}

/// The whitespace made redundant by removing `element`, after `CodeEditUtil.removeChild`.
///
/// Of two whitespaces brought together the one with fewer line breaks goes, or the left one if it
/// becomes trailing in its parent. A whitespace that starts the parent after the removal goes too.
fn redundant_whitespace_after_removal(element: &SyntaxElement) -> Option<SyntaxToken> {
    let is_whitespace = |token: &SyntaxToken| token.kind() == SyntaxKind::WHITE_SPACE.raw();
    let next = element.next_token().filter(is_whitespace)?;
    match element.prev_token().filter(is_whitespace) {
        Some(prev) => {
            let is_trailing = element.next_sibling_or_token().is_none()
                && prev
                    .next_sibling_or_token()
                    .is_none_or(|it| it == *element);
            let line_breaks = |token: &SyntaxToken| token.text().matches('\n').count();
            if is_trailing || line_breaks(&prev) < line_breaks(&next) {
                Some(prev)
            } else {
                Some(next)
            }
        }
        None => (element.prev_sibling_or_token().is_none()
            && element.next_sibling_or_token() == Some(SyntaxElement::Token(next.clone())))
        .then_some(next),
    }
}
