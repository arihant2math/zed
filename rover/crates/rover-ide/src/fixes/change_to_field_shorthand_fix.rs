//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ChangeToFieldShorthandFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsStructLiteralField;
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces `foo: foo` in a struct literal with the shorthand `foo`.
#[derive(Debug, Clone)]
pub struct ChangeToFieldShorthandFix {
    element: PsiNode<RsStructLiteralField>,
}

impl ChangeToFieldShorthandFix {
    pub fn new(element: PsiNode<RsStructLiteralField>) -> ChangeToFieldShorthandFix {
        ChangeToFieldShorthandFix { element }
    }

    /// Deletes the colon and the expression of `field`.
    pub fn apply_shorthand_init(
        ctx: &mut ActionContext<'_>,
        field: &PsiNode<RsStructLiteralField>,
    ) {
        let node = field.syntax_node(ctx.db);
        let mut editor = SyntaxEditor::new(node.syntax().clone());
        let removed = node
            .expr()
            .map(|expr| SyntaxElement::from(expr.syntax().clone()))
            .into_iter()
            .chain(node.colon().map(SyntaxElement::from));
        for element in removed {
            if let Some(whitespace) = element
                .prev_sibling_or_token()
                .filter(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw())
            {
                editor.delete(whitespace);
            }
            editor.delete(element);
        }
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot change to the field shorthand: {error}");
        }
    }
}

impl RsQuickFixBase for ChangeToFieldShorthandFix {
    type Element = PsiNode<RsStructLiteralField>;

    fn element(&self) -> &PsiNode<RsStructLiteralField> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.use.initialization.shorthand", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsStructLiteralField>) {
        ChangeToFieldShorthandFix::apply_shorthand_init(ctx, element);
    }
}
