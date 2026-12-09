//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/EscapeKeywordFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Turns a keyword used as an identifier into the raw identifier `r#keyword`.
#[derive(Debug, Clone)]
pub struct EscapeKeywordFix {
    element: SyntaxElement,
    is_keyword: bool,
}

impl EscapeKeywordFix {
    pub fn new(element: SyntaxElement, is_keyword: bool) -> EscapeKeywordFix {
        EscapeKeywordFix {
            element,
            is_keyword,
        }
    }
}

impl RsQuickFixBase for EscapeKeywordFix {
    type Element = SyntaxElement;

    fn element(&self) -> &SyntaxElement {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.name.escape.keyword", &[])
    }

    fn text(&self) -> String {
        if self.is_keyword {
            RsBundle::message("intention.name.escape.keyword", &[])
        } else {
            RsBundle::message("intention.name.escape.reserved.keyword", &[])
        }
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &SyntaxElement) {
        let name = element.text();
        let identifier = RsPsiFactory::new().create_identifier(&format!("r#{name}"));
        let root = match element {
            SyntaxElement::Node(node) => node.clone(),
            SyntaxElement::Token(token) => {
                let Some(parent) = token.parent() else {
                    return;
                };
                parent
            }
        };
        let mut editor = SyntaxEditor::new(root);
        editor.replace(element.clone(), identifier);
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot escape the keyword: {error}");
        }
    }
}
