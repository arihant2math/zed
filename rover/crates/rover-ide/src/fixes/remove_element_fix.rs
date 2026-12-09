//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveElementFix.kt

use rover_base::bundle::RsBundle;
use rover_syntax::red::SyntaxElement;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::syntax_editor::SyntaxEditor;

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
        if element.prev_sibling_or_token().is_none()
            && let Some(SyntaxElement::Token(whitespace)) = element.next_sibling_or_token()
            && whitespace.kind() == SyntaxKind::WHITE_SPACE.raw()
        {
            editor.delete(whitespace);
        }
        editor.delete(element);
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot remove {}: {error}", self.removing_element_name);
        }
    }
}
