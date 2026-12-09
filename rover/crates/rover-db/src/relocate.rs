//! Moving cached values of an edited file to its reparsed tree.
//!
//! A change inside a function body is not a Rust structure modification: the values cached
//! for other functions stay valid, like the values cached with the modification tracker of
//! an `RsModificationTrackerOwner`. Only the syntax nodes they refer to moved. Values that
//! implement [`Relocate`] are moved to the new tree instead of being dropped with it.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hash};
use std::sync::Arc;

use indexmap::IndexMap;
use rover_base::ids::{FileId, TreeId};
use rover_base::text::{TextRange, TextSize};
use rover_syntax::ptr::{NodeKey, SyntaxNodePtr};
use rover_syntax::red::{SyntaxNode, TreeOrigin};
use smol_str::SmolStr;

/// How the nodes of a file moved when its text changed in one contiguous range.
pub struct TreeRelocation {
    tree_id: TreeId,
    old_root: SyntaxNode,
    new_root: SyntaxNode,
    /// The changed range of the old text.
    changed: TextRange,
    /// The length of the text that replaced `changed`.
    inserted: TextSize,
}

impl TreeRelocation {
    /// The relocation from `old_root` with text `old_text` to `new_root` with text
    /// `new_text`, the trees of `file_id`.
    pub fn new(
        file_id: FileId,
        old_root: SyntaxNode,
        old_text: &str,
        new_root: SyntaxNode,
        new_text: &str,
    ) -> TreeRelocation {
        let prefix = old_text
            .bytes()
            .zip(new_text.bytes())
            .take_while(|(old, new)| old == new)
            .count();
        let max_suffix = old_text.len().min(new_text.len()) - prefix;
        let suffix = old_text
            .bytes()
            .rev()
            .zip(new_text.bytes().rev())
            .take(max_suffix)
            .take_while(|(old, new)| old == new)
            .count();
        let size = |len: usize| TextSize::try_from(len).unwrap_or(TextSize::from(u32::MAX));
        TreeRelocation {
            tree_id: TreeId::from_file(file_id),
            old_root,
            new_root,
            changed: TextRange::new(size(prefix), size(old_text.len() - suffix)),
            inserted: size(new_text.len() - suffix - prefix),
        }
    }

    pub fn tree_id(&self) -> TreeId {
        self.tree_id
    }

    /// The root of the reparsed tree.
    pub fn new_root(&self) -> &SyntaxNode {
        &self.new_root
    }

    /// The range of the new text that holds the text of `range` of the old text: `range`
    /// itself before the change, shifted after it, grown or shrunk if it strictly contains
    /// the change. `None` if the change touches `range` otherwise.
    fn relocate_range(&self, range: TextRange) -> Option<TextRange> {
        let changed = self.changed;
        if range.end() < changed.start() {
            Some(range)
        } else if range.start() > changed.end() {
            Some(TextRange::new(
                range.start() - changed.end() + changed.start() + self.inserted,
                range.end() - changed.end() + changed.start() + self.inserted,
            ))
        } else if range.start() < changed.start() && changed.end() < range.end() {
            Some(TextRange::new(
                range.start(),
                range.end() - changed.end() + changed.start() + self.inserted,
            ))
        } else {
            None
        }
    }

    /// The node of the new tree the node `ptr` points to in the old tree corresponds to, or
    /// `None` if the change touched the node.
    pub fn relocate_ptr(&self, ptr: SyntaxNodePtr) -> Option<SyntaxNode> {
        let ptr = SyntaxNodePtr {
            raw_kind: ptr.raw_kind,
            range: self.relocate_range(ptr.range)?,
        };
        ptr.to_node(&self.new_root)
    }

    /// Whether the nodes of `tree_id`, a tree other than the relocated one, stay valid.
    fn keeps_tree(&self, tree_id: TreeId) -> bool {
        tree_id != self.tree_id && tree_id.is_physical()
    }

    /// The key of the node of the new tree `key` corresponds to, or `None` if the change
    /// touched the node. Keys of ephemeral trees can't be relocated, since their trees may
    /// depend on the changed file.
    pub fn relocate_key(&self, key: NodeKey) -> Option<NodeKey> {
        if key.tree_id == self.tree_id {
            Some(self.relocate_ptr(key.ptr)?.node_key())
        } else if self.keeps_tree(key.tree_id) {
            Some(key)
        } else {
            None
        }
    }

    /// The node of the new tree `node` corresponds to, or `None` if the change touched the
    /// node or its tree may depend on the changed file.
    pub fn relocate_node(&self, node: &SyntaxNode) -> Option<SyntaxNode> {
        let tree_id = node.tree_id();
        if tree_id == self.tree_id {
            return self.relocate_ptr(SyntaxNodePtr::new(node));
        }
        let kept = match node.origin() {
            TreeOrigin::Physical(_) => self.keeps_tree(tree_id),
            TreeOrigin::MacroExpansion { call_tree, .. } => self.keeps_tree(*call_tree),
            TreeOrigin::CodeFragment { context_tree, .. } => self.keeps_tree(*context_tree),
            TreeOrigin::Doctest { host_file, .. } => self.keeps_tree(TreeId::from_file(*host_file)),
            TreeOrigin::Synthetic { .. } => true,
        };
        kept.then(|| node.clone())
    }

    /// The key of the node a value is cached for, if the change left the node and all of
    /// its contents untouched.
    pub(crate) fn relocate_owner(&self, key: NodeKey) -> Option<NodeKey> {
        if key.tree_id != self.tree_id {
            return None;
        }
        let range = key.ptr.range;
        if range.end() >= self.changed.start() && range.start() <= self.changed.end() {
            return None;
        }
        let old = key.ptr.to_node(&self.old_root)?;
        let new = self.relocate_ptr(key.ptr)?;
        (old.green() == new.green()).then(|| new.node_key())
    }
}

/// A value that refers to syntax nodes and can follow them to the reparsed tree of an edited
/// file. `relocate` returns `None` if the edit touched a node the value refers to.
pub trait Relocate: Sized {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<Self>;
}

macro_rules! relocate_unchanged {
    ($($ty:ty),* $(,)?) => {
        $(
            impl Relocate for $ty {
                fn relocate(&self, _: &TreeRelocation) -> Option<$ty> {
                    Some(self.clone())
                }
            }
        )*
    };
}

relocate_unchanged!(
    bool,
    char,
    u8,
    u16,
    u32,
    u64,
    usize,
    i8,
    i16,
    i32,
    i64,
    isize,
    f32,
    f64,
    String,
    SmolStr,
    FileId,
    &'static str,
);

impl Relocate for NodeKey {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<NodeKey> {
        relocation.relocate_key(*self)
    }
}

impl Relocate for SyntaxNode {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<SyntaxNode> {
        relocation.relocate_node(self)
    }
}

impl<T: Relocate> Relocate for Option<T> {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<Option<T>> {
        match self {
            Some(value) => Some(Some(value.relocate(relocation)?)),
            None => Some(None),
        }
    }
}

impl<T: Relocate> Relocate for Box<T> {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<Box<T>> {
        Some(Box::new((**self).relocate(relocation)?))
    }
}

impl<T: Relocate> Relocate for Arc<T> {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<Arc<T>> {
        Some(Arc::new((**self).relocate(relocation)?))
    }
}

impl<T: Relocate> Relocate for triomphe::Arc<T> {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<triomphe::Arc<T>> {
        Some(triomphe::Arc::new((**self).relocate(relocation)?))
    }
}

impl<T: Relocate> Relocate for Vec<T> {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<Vec<T>> {
        self.iter().map(|it| it.relocate(relocation)).collect()
    }
}

impl<A: Relocate, B: Relocate> Relocate for (A, B) {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<(A, B)> {
        Some((self.0.relocate(relocation)?, self.1.relocate(relocation)?))
    }
}

impl<K, V, S> Relocate for HashMap<K, V, S>
where
    K: Relocate + Eq + Hash,
    V: Relocate,
    S: BuildHasher + Default,
{
    fn relocate(&self, relocation: &TreeRelocation) -> Option<HashMap<K, V, S>> {
        self.iter()
            .map(|(key, value)| Some((key.relocate(relocation)?, value.relocate(relocation)?)))
            .collect()
    }
}

impl<T, S> Relocate for HashSet<T, S>
where
    T: Relocate + Eq + Hash,
    S: BuildHasher + Default,
{
    fn relocate(&self, relocation: &TreeRelocation) -> Option<HashSet<T, S>> {
        self.iter().map(|it| it.relocate(relocation)).collect()
    }
}

impl<K, V, S> Relocate for IndexMap<K, V, S>
where
    K: Relocate + Eq + Hash,
    V: Relocate,
    S: BuildHasher + Default,
{
    fn relocate(&self, relocation: &TreeRelocation) -> Option<IndexMap<K, V, S>> {
        self.iter()
            .map(|(key, value)| Some((key.relocate(relocation)?, value.relocate(relocation)?)))
            .collect()
    }
}
