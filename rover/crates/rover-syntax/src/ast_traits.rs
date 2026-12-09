use std::marker::PhantomData;

use crate::green::RawSyntaxKind;
use crate::red::{SyntaxNode, SyntaxNodeChildren, SyntaxToken};
use crate::token_set::TokenSet;

/// A typed view of a [`SyntaxNode`] of particular kinds.
pub trait AstNode {
    fn can_cast(kind: RawSyntaxKind) -> bool
    where
        Self: Sized;

    fn cast(syntax: SyntaxNode) -> Option<Self>
    where
        Self: Sized;

    fn syntax(&self) -> &SyntaxNode;

    fn clone_subtree(&self) -> Self
    where
        Self: Sized,
    {
        Self::cast(SyntaxNode::new_detached(self.syntax().green().clone()))
            .expect("invariant: a detached copy keeps the node kind")
    }
}

/// A typed view of a [`SyntaxToken`] of particular kinds.
pub trait AstToken {
    fn can_cast(kind: RawSyntaxKind) -> bool
    where
        Self: Sized;

    fn cast(syntax: SyntaxToken) -> Option<Self>
    where
        Self: Sized;

    fn syntax(&self) -> &SyntaxToken;

    fn text(&self) -> &str {
        self.syntax().text()
    }
}

/// The children of a node that can be cast to `N`, without allocating a collection.
#[derive(Debug, Clone)]
pub struct AstChildren<N> {
    inner: SyntaxNodeChildren,
    _node: PhantomData<fn() -> N>,
}

impl<N> AstChildren<N> {
    pub fn new(parent: &SyntaxNode) -> AstChildren<N> {
        AstChildren {
            inner: parent.children(),
            _node: PhantomData,
        }
    }
}

impl<N: AstNode> Iterator for AstChildren<N> {
    type Item = N;

    fn next(&mut self) -> Option<N> {
        self.inner.find_map(N::cast)
    }
}

/// Child lookup helpers used by the generated AST accessors.
pub mod support {
    use super::*;

    /// The first child node castable to `N`, IntelliJ's `PsiTreeUtil.getChildOfType`.
    pub fn child<N: AstNode>(parent: &SyntaxNode) -> Option<N> {
        parent.children().find_map(N::cast)
    }

    /// The `n`-th child node castable to `N`.
    pub fn nth_child<N: AstNode>(parent: &SyntaxNode, n: usize) -> Option<N> {
        children::<N>(parent).nth(n)
    }

    /// All child nodes castable to `N`, IntelliJ's `PsiTreeUtil.getChildrenOfTypeAsList`.
    pub fn children<N: AstNode>(parent: &SyntaxNode) -> AstChildren<N> {
        AstChildren::new(parent)
    }

    /// The first child token of `kind`, IntelliJ's `findChildByType`.
    pub fn token(parent: &SyntaxNode, kind: RawSyntaxKind) -> Option<SyntaxToken> {
        parent
            .children_with_tokens()
            .filter_map(|child| child.into_token())
            .find(|token| token.kind() == kind)
    }

    /// The first child token with a kind in `kinds`.
    pub fn token_in(parent: &SyntaxNode, kinds: TokenSet) -> Option<SyntaxToken> {
        parent
            .children_with_tokens()
            .filter_map(|child| child.into_token())
            .find(|token| kinds.contains(token.kind()))
    }

    /// All child tokens of `kind`.
    pub fn tokens(
        parent: &SyntaxNode,
        kind: RawSyntaxKind,
    ) -> impl Iterator<Item = SyntaxToken> + use<> {
        parent
            .children_with_tokens()
            .filter_map(|child| child.into_token())
            .filter(move |token| token.kind() == kind)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::green::tests::{COMMA, IDENT, ITEM, LIST, ROOT, WHITESPACE, sample_tree};

    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    pub struct Item(SyntaxNode);

    impl AstNode for Item {
        fn can_cast(kind: RawSyntaxKind) -> bool {
            kind == ITEM
        }

        fn cast(syntax: SyntaxNode) -> Option<Item> {
            Self::can_cast(syntax.kind()).then(|| Item(syntax))
        }

        fn syntax(&self) -> &SyntaxNode {
            &self.0
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    pub struct List(SyntaxNode);

    impl AstNode for List {
        fn can_cast(kind: RawSyntaxKind) -> bool {
            kind == LIST
        }

        fn cast(syntax: SyntaxNode) -> Option<List> {
            Self::can_cast(syntax.kind()).then(|| List(syntax))
        }

        fn syntax(&self) -> &SyntaxNode {
            &self.0
        }
    }

    impl List {
        pub fn items(&self) -> AstChildren<Item> {
            support::children(&self.0)
        }

        pub fn comma(&self) -> Option<SyntaxToken> {
            support::token(&self.0, COMMA)
        }
    }

    struct Ident(SyntaxToken);

    impl AstToken for Ident {
        fn can_cast(kind: RawSyntaxKind) -> bool {
            kind == IDENT
        }

        fn cast(syntax: SyntaxToken) -> Option<Ident> {
            Self::can_cast(syntax.kind()).then(|| Ident(syntax))
        }

        fn syntax(&self) -> &SyntaxToken {
            &self.0
        }
    }

    #[test]
    fn typed_children() {
        let root = SyntaxNode::new_detached(sample_tree());
        assert_eq!(root.kind(), ROOT);
        let list: List = support::child(&root).unwrap();
        let texts: Vec<_> = list.items().map(|item| item.syntax().text()).collect();
        assert_eq!(texts, ["a", "b"]);
        assert_eq!(
            support::nth_child::<Item>(list.syntax(), 1)
                .unwrap()
                .syntax()
                .text(),
            "b"
        );
        assert!(support::child::<Item>(&root).is_none());
        assert_eq!(list.comma().unwrap().text(), ",");
        assert!(support::token(&root, COMMA).is_none());
        assert_eq!(
            support::token_in(&root, TokenSet::new(&[COMMA, IDENT]))
                .unwrap()
                .text(),
            "c"
        );
        assert_eq!(support::tokens(list.syntax(), WHITESPACE).count(), 1);
        let ident = root.last_token().and_then(Ident::cast).unwrap();
        assert_eq!(ident.text(), "c");
    }

    #[test]
    fn clone_subtree_detaches() {
        let root = SyntaxNode::new_detached(sample_tree());
        let list: List = support::child(&root).unwrap();
        let copy = list.clone_subtree();
        assert!(copy.syntax().is_root());
        assert_eq!(copy.syntax().text(), list.syntax().text());
        assert_ne!(copy.syntax().tree_id(), list.syntax().tree_id());
    }
}
