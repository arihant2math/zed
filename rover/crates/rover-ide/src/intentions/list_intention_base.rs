//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ListIntentionBase.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::PsiElementSyntaxElementExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{Direction, SyntaxElement, SyntaxNode, SyntaxToken};

/// The common part of the intentions that put the elements of a comma-separated list (parameters,
/// arguments, fields, variants) on separate lines or on one line.
pub trait ListIntentionBase: Send + Sync {
    type List: AstNode + 'static;
    type Element: AstNode;

    /// The text of the intention, which is also its family name.
    fn intention_text(&self) -> String;

    /// The list `element` belongs to: its nearest strict ancestor of type [`Self::List`].
    fn list_context(&self, _db: &RoverDb, element: &SyntaxToken) -> Option<PsiNode<Self::List>> {
        element
            .parent_ancestors()
            .find_map(Self::List::cast)
            .map(PsiNode::new)
    }

    /// The elements of the list, by default its children of type [`Self::Element`].
    fn get_elements(&self, db: &RoverDb, context: &PsiNode<Self::List>) -> Vec<SyntaxElement> {
        context
            .syntax(db)
            .children()
            .filter(|child| Self::Element::can_cast(child.kind()))
            .map(SyntaxElement::Node)
            .collect()
    }

    /// The last leaf belonging to `element` in the list: the comma after it if there is one.
    fn get_end_element(
        &self,
        _db: &RoverDb,
        _ctx: &PsiNode<Self::List>,
        element: &SyntaxElement,
    ) -> SyntaxElement {
        comma_after(element).unwrap_or_else(|| element.clone())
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
        line_break::<Self::Element>(element.siblings_with_tokens(Direction::Next).skip(1))
    }

    fn has_line_break_before(&self, element: &SyntaxElement) -> bool {
        self.prev_break(element).is_some()
    }

    /// The whitespace containing a line break between the previous list element and `element`.
    fn prev_break(&self, element: &SyntaxElement) -> Option<SyntaxToken> {
        line_break::<Self::Element>(element.siblings_with_tokens(Direction::Prev).skip(1))
    }

    /// Whether `element` contains a `//` comment, which would comment out the rest of the list if
    /// the list were joined into one line.
    fn has_eol_comment(&self, element: &SyntaxNode) -> bool {
        element
            .descendants_with_tokens()
            .any(|descendant| descendant.kind() == SyntaxKind::EOL_COMMENT.raw())
    }
}

/// The comma following `element`, skipping comments.
pub(crate) fn comma_after(element: &SyntaxElement) -> Option<SyntaxElement> {
    element
        .get_next_non_comment_sibling()
        .filter(|next| next.kind() == SyntaxKind::COMMA.raw())
}

/// The first whitespace containing a line break among `siblings`, stopping at the next list
/// element of type `E`.
fn line_break<E: AstNode>(siblings: impl Iterator<Item = SyntaxElement>) -> Option<SyntaxToken> {
    siblings
        .take_while(
            |sibling| !matches!(sibling, SyntaxElement::Node(node) if E::can_cast(node.kind())),
        )
        .find_map(|sibling| {
            sibling.into_token().filter(|token| {
                token.kind() == SyntaxKind::WHITE_SPACE.raw() && token.text().contains('\n')
            })
        })
}
