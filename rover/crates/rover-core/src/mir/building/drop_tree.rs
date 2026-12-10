//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/building/DropTree.kt

use rustc_hash::FxHashMap;

use crate::mir::building::{Drop, DropKind, DropTreeBuilder};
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

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/scope.rs#L307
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
        self.link_blocks(&blocks);
        blocks
    }

    /// Creates the blocks of the reachable drops. Consecutive drops share a block unless a drop
    /// is reached in more than one way.
    fn assign_blocks(
        &self,
        drop_tree_builder: &mut impl DropTreeBuilder,
        blocks: &mut FxHashMap<DropNode, MirBasicBlockImpl>,
    ) {
        #[derive(Clone, Copy)]
        enum NeedsBlock {
            /// The drop is unreachable.
            No,
            /// The drop is only reachable through the drop with the given index.
            Shares(DropNode),
            /// The drop is reached in more than one way or is an entry point.
            Own,
        }

        let mut needs_block = vec![NeedsBlock::No; self.nodes.len()];
        if blocks.contains_key(&self.root) {
            needs_block[self.root.0] = NeedsBlock::Own;
        }

        // A drop is always added after the drop it continues with, so iterating in reverse
        // visits every drop before its successor.
        for index in (0..self.nodes.len()).rev() {
            let node = DropNode(index);
            if let Some(entry_blocks) = self.entry_points.get(&node) {
                let block = blocks
                    .entry(node)
                    .or_insert_with(|| drop_tree_builder.make_block())
                    .clone();
                needs_block[index] = NeedsBlock::Own;
                for entry_block in entry_blocks.iter().rev() {
                    drop_tree_builder.add_entry(entry_block, &block);
                }
            }
            match needs_block[index] {
                NeedsBlock::No => continue,
                NeedsBlock::Own => {
                    blocks
                        .entry(node)
                        .or_insert_with(|| drop_tree_builder.make_block());
                }
                NeedsBlock::Shares(previous) => {
                    let block = blocks[&previous].clone();
                    blocks.insert(node, block);
                }
            }
            if let DropNodeKind::Default { next, .. } = self.nodes[index].kind {
                needs_block[next.0] = match needs_block[next.0] {
                    NeedsBlock::No => NeedsBlock::Shares(node),
                    NeedsBlock::Shares(_) | NeedsBlock::Own => NeedsBlock::Own,
                };
            }
        }
    }

    /// Fills the blocks of the drops with `StorageDead` statements and links them to the blocks
    /// of their successors.
    fn link_blocks(&self, blocks: &FxHashMap<DropNode, MirBasicBlockImpl>) {
        for (index, node) in self.nodes.iter().enumerate().rev() {
            let Some(block) = blocks.get(&DropNode(index)) else {
                continue;
            };
            let DropNodeKind::Default { next, drop } = &node.kind else {
                continue;
            };
            if drop.kind == DropKind::Storage {
                block.push_storage_dead(drop.local.clone(), drop.source.clone());
            }
            let target = &blocks[next];
            if target != block {
                block.terminate_with_goto(target.clone(), Some(drop.source.clone()));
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
}
