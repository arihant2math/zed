//! Ported from intellij-rust: src/main/kotlin/org/rust/openapiext/ast.kt

use std::iter;

use crate::red::SyntaxElement;

pub trait AstExt {
    /// Invokes `action` for each child of this element, tokens included.
    fn for_each_child(&self, action: impl FnMut(SyntaxElement));

    /// This element followed by its ancestors up to the root of the tree.
    fn ancestors(&self) -> impl Iterator<Item = SyntaxElement> + use<Self>;
}

impl AstExt for SyntaxElement {
    fn for_each_child(&self, action: impl FnMut(SyntaxElement)) {
        if let SyntaxElement::Node(node) = self {
            node.children_with_tokens().for_each(action);
        }
    }

    fn ancestors(&self) -> impl Iterator<Item = SyntaxElement> + use<> {
        iter::successors(Some(self.clone()), |element| {
            element.parent().map(SyntaxElement::from)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::green::tests::{COMMA, IDENT, ITEM, LIST, ROOT, WHITESPACE, sample_tree};
    use crate::red::SyntaxNode;

    #[test]
    fn for_each_child_visits_tokens() {
        let root = SyntaxNode::new_detached(sample_tree());
        let list = SyntaxElement::from(root.first_child().unwrap());
        let mut kinds = Vec::new();
        list.for_each_child(|child| kinds.push(child.kind()));
        assert_eq!(kinds, [ITEM, COMMA, WHITESPACE, ITEM]);
        let mut visited = false;
        SyntaxElement::from(root.last_token().unwrap()).for_each_child(|_| visited = true);
        assert!(!visited);
    }

    #[test]
    fn ancestors_include_self_and_stop_at_root() {
        let root = SyntaxNode::new_detached(sample_tree());
        let token = root.first_token().unwrap();
        let kinds: Vec<_> = SyntaxElement::from(token)
            .ancestors()
            .map(|e| e.kind())
            .collect();
        assert_eq!(kinds, [IDENT, ITEM, LIST, ROOT]);
    }
}
