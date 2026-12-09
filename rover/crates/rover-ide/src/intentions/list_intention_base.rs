//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ListIntentionBase.kt

use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};

/// The common part of the intentions that put the elements of a comma-separated list (parameters,
/// arguments, fields, variants) on separate lines or on one line.
pub trait ListIntentionBase: Send + Sync {
    type List: AstNode + 'static;
    type Element: AstNode;

    /// The text of the intention, which is also its family name.
    fn intention_text(&self) -> String;

    /// The list `element` belongs to: its nearest strict ancestor of type [`Self::List`].
    fn list_context(&self, db: &RoverDb, element: &SyntaxToken) -> Option<PsiNode<Self::List>> {
        todo!()
    }

    /// The elements of the list, by default its children of type [`Self::Element`].
    fn get_elements(&self, db: &RoverDb, context: &PsiNode<Self::List>) -> Vec<SyntaxElement> {
        todo!()
    }

    /// The last leaf belonging to `element` in the list: the comma after it if there is one.
    fn get_end_element(
        &self,
        db: &RoverDb,
        ctx: &PsiNode<Self::List>,
        element: &SyntaxElement,
    ) -> SyntaxElement {
        todo!()
    }

    fn has_line_break_after(
        &self,
        db: &RoverDb,
        ctx: &PsiNode<Self::List>,
        element: &SyntaxElement,
    ) -> bool {
        self.next_break(&self.get_end_element(db, ctx, element))
            .is_some()
    }

    /// The whitespace containing a line break between `element` and the next list element.
    fn next_break(&self, element: &SyntaxElement) -> Option<SyntaxToken> {
        todo!()
    }

    fn has_line_break_before(&self, element: &SyntaxElement) -> bool {
        self.prev_break(element).is_some()
    }

    /// The whitespace containing a line break between the previous list element and `element`.
    fn prev_break(&self, element: &SyntaxElement) -> Option<SyntaxToken> {
        todo!()
    }

    /// Whether `element` contains a `//` comment, which would comment out the rest of the list if
    /// the list were joined into one line.
    fn has_eol_comment(&self, element: &SyntaxNode) -> bool {
        todo!()
    }
}

/// The comma following `element`, skipping comments.
fn comma_after(element: &SyntaxElement) -> Option<SyntaxElement> {
    todo!()
}

/// The first whitespace containing a line break among `siblings`, stopping at the next list
/// element of type `E`.
fn line_break<E: AstNode>(siblings: impl Iterator<Item = SyntaxElement>) -> Option<SyntaxToken> {
    todo!()
}
