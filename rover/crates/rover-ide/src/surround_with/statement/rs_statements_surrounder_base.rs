//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/surroundWith/statement/RsStatementsSurrounderBase.kt

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiNode;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsBlock;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;

use crate::framework::action::ActionContext;
use crate::surround_with::utils::UtilsExt;

pub trait RsStatementsSurrounderBase {
    type Template: AstNode;

    fn create_template(&self) -> (Self::Template, RsBlock);

    fn is_applicable(&self, elements: &[SyntaxElement]) -> bool {
        !elements.is_empty()
    }

    fn surround_with_template(
        &self,
        ctx: &mut ActionContext<'_>,
        elements: &[SyntaxElement],
    ) -> Self::Template {
        try_surround_with_template(self, ctx, elements).unwrap_or_else(|| self.create_template().0)
    }
}

pub trait SimpleBlock: RsStatementsSurrounderBase {
    fn surround_elements(
        &self,
        ctx: &mut ActionContext<'_>,
        elements: &[SyntaxElement],
    ) -> Option<TextRange> {
        let template = try_surround_with_template(self, ctx, elements)?;
        let first_child = template.syntax().first_child_or_token()?;
        Some(TextRange::at(
            first_child.text_range().end(),
            TextSize::new(0),
        ))
    }
}

pub trait BlockWithCondition: RsStatementsSurrounderBase {
    fn condition_range(&self, expression: &Self::Template) -> TextRange;

    fn surround_elements(
        &self,
        ctx: &mut ActionContext<'_>,
        elements: &[SyntaxElement],
    ) -> Option<TextRange> {
        let template = try_surround_with_template(self, ctx, elements)?;
        let range = self.condition_range(&template);
        let file_id = template.syntax().file_id()?;
        match ctx.editor() {
            Some(editor) => {
                if let Err(error) = editor.delete_string(range) {
                    tracing::error!("cannot delete the template condition: {error}");
                    return None;
                }
            }
            None => {
                if let Err(error) = ctx
                    .transaction
                    .add_file_edit(file_id, TextEdit::delete(range))
                {
                    tracing::error!("cannot delete the template condition: {error}");
                    return None;
                }
            }
        }
        Some(TextRange::at(range.start(), TextSize::new(0)))
    }
}

/// Moves `elements` into the block of the template and puts the template in their place.
/// Returns the template as it is in the committed tree, or `None` if it cannot be found
/// there.
fn try_surround_with_template<S: RsStatementsSurrounderBase + ?Sized>(
    surrounder: &S,
    ctx: &mut ActionContext<'_>,
    elements: &[SyntaxElement],
) -> Option<S::Template> {
    let (first, last) = (elements.first()?, elements.last()?);
    let Some(container) = first.parent() else {
        tracing::error!("the surrounded elements have no parent");
        return None;
    };
    let file_id = container.file_id()?;
    let start = first.text_range().start();

    let (template, block) = surrounder.create_template();
    let mut editor = SyntaxEditor::new(container);
    PsiNode::new(block).add_statements(ctx.db, &mut editor, elements);
    editor.insert_before(first.clone(), template.syntax().clone());
    editor.delete_all(first.clone()..=last.clone());
    if let Err(error) = ctx.add_syntax_edit(editor).and_then(|()| ctx.commit()) {
        tracing::error!("cannot surround the elements: {error}");
        return None;
    }

    let root = ctx.db.rust_syntax(file_id)?;
    find_template(&root, start)
}

fn find_template<T: AstNode>(root: &SyntaxNode, start: TextSize) -> Option<T> {
    root.token_at_offset(start)
        .right_biased()?
        .parent()?
        .ancestors()
        .filter(|node| node.text_range().start() == start)
        .find_map(T::cast)
}
