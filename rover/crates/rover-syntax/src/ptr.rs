use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

use rover_base::ids::TreeId;
use rover_base::text::TextRange;

use crate::ast_traits::AstNode;
use crate::green::RawSyntaxKind;
use crate::red::SyntaxNode;

/// A position independent of any particular red tree instance that identifies a node by its
/// kind and range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SyntaxNodePtr {
    pub raw_kind: RawSyntaxKind,
    pub range: TextRange,
}

impl SyntaxNodePtr {
    pub fn new(node: &SyntaxNode) -> SyntaxNodePtr {
        SyntaxNodePtr {
            raw_kind: node.kind(),
            range: node.text_range(),
        }
    }

    pub fn kind(&self) -> RawSyntaxKind {
        self.raw_kind
    }

    pub fn text_range(&self) -> TextRange {
        self.range
    }

    /// Resolves the pointer in the tree of `root`, descending only through nodes covering the
    /// range. Among nested nodes with equal ranges and kinds the outermost one is returned,
    /// which is the one [`SyntaxNodePtr::new`] was called on whenever the tree is unchanged.
    pub fn to_node(self, root: &SyntaxNode) -> Option<SyntaxNode> {
        let root = root.root();
        if !root.text_range().contains_range(self.range) {
            return None;
        }
        self.find_in(&root)
    }

    fn find_in(&self, node: &SyntaxNode) -> Option<SyntaxNode> {
        if node.kind() == self.raw_kind && node.text_range() == self.range {
            return Some(node.clone());
        }
        let candidates: Vec<usize> = node.child_indices_covering(self.range).collect();
        candidates.into_iter().rev().find_map(|index| {
            let child = node.child_element(index)?.into_node()?;
            self.find_in(&child)
        })
    }
}

/// The canonical identity of a syntax node across all trees: physical files, macro
/// expansions, code fragments, doctests and synthetic trees.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeKey {
    pub tree_id: TreeId,
    pub ptr: SyntaxNodePtr,
}

impl NodeKey {
    pub fn new(tree_id: TreeId, ptr: SyntaxNodePtr) -> NodeKey {
        NodeKey { tree_id, ptr }
    }

    /// Resolves the key in the tree of `root`, which must be the tree the key belongs to.
    pub fn to_node(self, root: &SyntaxNode) -> Option<SyntaxNode> {
        if root.tree_id() != self.tree_id {
            return None;
        }
        self.ptr.to_node(root)
    }
}

/// A [`SyntaxNodePtr`] remembering the typed AST node it points to.
pub struct AstPtr<N: AstNode> {
    raw: SyntaxNodePtr,
    _node: PhantomData<fn() -> N>,
}

impl<N: AstNode> AstPtr<N> {
    pub fn new(node: &N) -> AstPtr<N> {
        AstPtr {
            raw: SyntaxNodePtr::new(node.syntax()),
            _node: PhantomData,
        }
    }

    pub fn syntax_node_ptr(&self) -> SyntaxNodePtr {
        self.raw
    }

    pub fn text_range(&self) -> TextRange {
        self.raw.range
    }

    pub fn to_node(self, root: &SyntaxNode) -> Option<N> {
        N::cast(self.raw.to_node(root)?)
    }

    pub fn cast<U: AstNode>(self) -> Option<AstPtr<U>> {
        U::can_cast(self.raw.raw_kind).then_some(AstPtr {
            raw: self.raw,
            _node: PhantomData,
        })
    }
}

impl<N: AstNode> Clone for AstPtr<N> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<N: AstNode> Copy for AstPtr<N> {}

impl<N: AstNode> PartialEq for AstPtr<N> {
    fn eq(&self, other: &Self) -> bool {
        self.raw == other.raw
    }
}

impl<N: AstNode> Eq for AstPtr<N> {}

impl<N: AstNode> Hash for AstPtr<N> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.raw.hash(state);
    }
}

impl<N: AstNode> fmt::Debug for AstPtr<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("AstPtr").field(&self.raw).finish()
    }
}

impl<N: AstNode> From<AstPtr<N>> for SyntaxNodePtr {
    fn from(ptr: AstPtr<N>) -> SyntaxNodePtr {
        ptr.raw
    }
}

#[cfg(test)]
mod tests {
    use rover_base::ids::FileId;
    use rover_base::text::TextSize;

    use super::*;
    use crate::green::tests::{ITEM, LIST, ROOT, sample_tree};
    use crate::green::{GreenNode, GreenToken};
    use crate::red::TreeOrigin;

    #[test]
    fn ptr_round_trips_every_node() {
        let root = SyntaxNode::new_root(sample_tree(), TreeOrigin::Physical(FileId(3)));
        for node in root.descendants() {
            let ptr = SyntaxNodePtr::new(&node);
            assert_eq!(ptr.to_node(&root), Some(node.clone()));
            assert_eq!(node.node_key().to_node(&root), Some(node));
        }
    }

    #[test]
    fn ptr_resolves_in_a_fresh_tree_instance() {
        let first = SyntaxNode::new_root(sample_tree(), TreeOrigin::Physical(FileId(3)));
        let second = SyntaxNode::new_root(sample_tree(), TreeOrigin::Physical(FileId(3)));
        let item = first
            .descendants()
            .filter(|n| n.kind() == ITEM)
            .nth(1)
            .unwrap();
        let resolved = item.node_key().to_node(&second).unwrap();
        assert_eq!(resolved.text(), "b");
        assert_eq!(resolved.node_key(), item.node_key());
        assert_ne!(resolved, item);
    }

    #[test]
    fn node_keys_differ_between_trees() {
        let file = SyntaxNode::new_root(sample_tree(), TreeOrigin::Physical(FileId(3)));
        let synthetic = SyntaxNode::new_detached(sample_tree());
        assert_ne!(file.node_key(), synthetic.node_key());
        assert_eq!(file.node_key().ptr, synthetic.node_key().ptr);
        assert_eq!(file.node_key().to_node(&synthetic), None);
        assert_eq!(file.node_key().tree_id, TreeId::from_file(FileId(3)));
    }

    #[test]
    fn nested_nodes_with_equal_ranges() {
        let inner = GreenNode::new(ITEM, [GreenToken::new(ITEM, "x").into()]);
        let middle = GreenNode::new(LIST, [inner.into()]);
        let outer = GreenNode::new(ROOT, [middle.into()]);
        let root = SyntaxNode::new_detached(outer);
        let nodes: Vec<_> = root.descendants().collect();
        assert_eq!(nodes.len(), 3);
        for node in nodes {
            assert_eq!(SyntaxNodePtr::new(&node).to_node(&root), Some(node));
        }
        let missing = SyntaxNodePtr {
            raw_kind: ITEM,
            range: TextRange::at(TextSize::new(0), TextSize::new(2)),
        };
        assert_eq!(missing.to_node(&root), None);
    }
}
