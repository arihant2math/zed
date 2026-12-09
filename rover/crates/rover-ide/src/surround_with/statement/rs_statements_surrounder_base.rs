//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/surroundWith/statement/RsStatementsSurrounderBase.kt

use rover_base::text::TextRange;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsBlock;
use rover_syntax::red::SyntaxElement;

use crate::framework::action::ActionContext;

/// A code transformation offered by "Surround With", IntelliJ's `Surrounder`.
pub trait Surrounder: Send + Sync {
    fn template_description(&self) -> String;

    fn is_applicable(&self, elements: &[SyntaxElement]) -> bool;

    /// Surrounds `elements` and returns the range the caret is placed at afterwards.
    fn surround_elements(
        &self,
        ctx: &mut ActionContext<'_>,
        elements: &[SyntaxElement],
    ) -> Option<TextRange>;
}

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
        todo!()
    }
}

pub trait SimpleBlock: RsStatementsSurrounderBase {
    fn surround_elements(
        &self,
        ctx: &mut ActionContext<'_>,
        elements: &[SyntaxElement],
    ) -> Option<TextRange> {
        todo!()
    }
}

pub trait BlockWithCondition: RsStatementsSurrounderBase {
    fn condition_range(&self, expression: &Self::Template) -> TextRange;

    fn surround_elements(
        &self,
        ctx: &mut ActionContext<'_>,
        elements: &[SyntaxElement],
    ) -> Option<TextRange> {
        todo!()
    }
}
