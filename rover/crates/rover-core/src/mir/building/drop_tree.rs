//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/building/DropTree.kt

use rustc_hash::FxHashMap;

use crate::mir::building::{Drop, DropTreeBuilder};
use crate::mir::schemas::impls::MirBasicBlockImpl;

/// A handle to a node of a [`DropTree`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DropNode(usize);

#[derive(Debug, Clone)]
pub struct DropNodeData {
    pub previous: Vec<DropNode>,
    pub kind: DropNodeKind,
}

#[derive(Debug, Clone)]
pub enum DropNodeKind {
    Root,
    Default { next: DropNode, drop: Drop },
}

#[derive(Debug, Clone)]
pub struct DropTree {
    pub root: DropNode,
    nodes: Vec<DropNodeData>,
    entry_points: FxHashMap<DropNode, Vec<MirBasicBlockImpl>>,
}

impl Default for DropTree {
    fn default() -> Self {
        DropTree::new()
    }
}

impl DropTree {
    pub fn new() -> DropTree {
        DropTree {
            root: DropNode(0),
            nodes: vec![DropNodeData {
                previous: Vec::new(),
                kind: DropNodeKind::Root,
            }],
            entry_points: FxHashMap::default(),
        }
    }

    pub fn node(&self, node: DropNode) -> &DropNodeData {
        &self.nodes[node.0]
    }

    pub fn add_entry(&mut self, from: MirBasicBlockImpl, to: DropNode) {
        self.entry_points.entry(to).or_default().push(from);
    }

    pub fn build_mir(
        &self,
        mut drop_tree_builder: impl DropTreeBuilder,
        first: Option<MirBasicBlockImpl>,
    ) -> FxHashMap<DropNode, MirBasicBlockImpl> {
        let mut blocks = FxHashMap::default();
        if let Some(first) = first {
            blocks.insert(self.root, first);
        }
        self.assign_blocks(&mut drop_tree_builder, &mut blocks);
        blocks
    }

    fn assign_blocks(
        &self,
        drop_tree_builder: &mut impl DropTreeBuilder,
        blocks: &mut FxHashMap<DropNode, MirBasicBlockImpl>,
    ) {
        for drop in self.iter(self.root) {
            let Some(drop_blocks) = self.entry_points.get(&drop) else {
                continue;
            };
            let block = blocks
                .entry(drop)
                .or_insert_with(|| drop_tree_builder.make_block())
                .clone();
            for entry_block in drop_blocks.iter().rev() {
                drop_tree_builder.add_entry(entry_block, &block);
            }
        }
    }

    pub fn add_drop(&mut self, drop: Drop, next: DropNode) -> DropNode {
        let node = DropNode(self.nodes.len());
        self.nodes.push(DropNodeData {
            previous: Vec::new(),
            kind: DropNodeKind::Default { next, drop },
        });
        self.nodes[next.0].previous.push(node);
        node
    }

    /// Iterates over `node` itself and its previous drops.
    pub fn iter(&self, node: DropNode) -> impl Iterator<Item = DropNode> + '_ {
        let previous = self.nodes[node.0]
            .previous
            .iter()
            .flat_map(|it| self.nodes[it.0].previous.iter().copied());
        std::iter::once(node).chain(previous)
    }
}
