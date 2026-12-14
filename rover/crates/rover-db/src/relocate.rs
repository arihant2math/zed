//! Moving cached values of an edited file to its reparsed tree.
//!
//! A change inside a function body is not a Rust structure modification: the values cached
//! for other functions stay valid, like the values cached with the modification tracker of
//! an `RsModificationTrackerOwner`. Only the syntax nodes they refer to moved. Values that
//! implement [`Relocate`] are moved to the new tree instead of being dropped with it.
//!
//! Values computed for a file can also be moved to a copy of the file, so that completion
//! reuses them for the copy it runs on.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hash};
use std::sync::Arc;

use indexmap::IndexMap;
use rover_base::ids::{FileId, TreeId};
use rover_base::text::{TextRange, TextSize};
use rover_syntax::ptr::{NodeKey, PtrResolver, SyntaxNodePtr};
use rover_syntax::red::{SyntaxNode, TreeOrigin};
use smol_str::SmolStr;

/// How the nodes of a tree move to another tree.
pub struct TreeRelocation {
    tree_id: TreeId,
    old_root: SyntaxNode,
    new_root: SyntaxNode,
    kind: RelocationKind,
    /// Ranges of the old text whose nodes may mean something else after the change even if
    /// the change did not touch them, see [`TreeRelocation::with_invalidated_scopes`].
    invalidated: Vec<TextRange>,
}

enum RelocationKind {
    /// The text of a file changed in one contiguous range and the file was reparsed.
    Edit {
        /// The changed range of the old text.
        changed: TextRange,
        /// The length of the text that replaced `changed`.
        inserted: TextSize,
    },
    /// The nodes of the old tree paired with nodes of a copy of it, like the copy completion
    /// runs on, move to their counterparts; all other nodes stay where they are.
    Copy {
        moved: HashMap<SyntaxNodePtr, SyntaxNode>,
    },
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
            kind: RelocationKind::Edit {
                changed: TextRange::new(size(prefix), size(old_text.len() - suffix)),
                inserted: size(new_text.len() - suffix - prefix),
            },
            invalidated: Vec::new(),
        }
    }

    /// The relocation of the nodes `moved` maps from the tree of `old_root` to nodes of the
    /// tree of `new_root`. Nodes not in `moved`, of either tree or of other trees, are kept.
    pub fn to_copy(
        old_root: SyntaxNode,
        new_root: SyntaxNode,
        moved: HashMap<SyntaxNodePtr, SyntaxNode>,
    ) -> TreeRelocation {
        TreeRelocation {
            tree_id: old_root.tree_id(),
            old_root,
            new_root,
            kind: RelocationKind::Copy { moved },
            invalidated: Vec::new(),
        }
    }

    /// The relocation that drops the nodes of the tree of `root`, whatever version of the
    /// tree they belong to, and those of the macro expansions of its macro calls, and keeps
    /// the nodes of other files: values that refer to a node of the file fail to relocate.
    pub fn dropping(root: SyntaxNode) -> TreeRelocation {
        let end = root.text_range().end();
        TreeRelocation {
            tree_id: root.tree_id(),
            old_root: root.clone(),
            new_root: root,
            kind: RelocationKind::Edit {
                changed: TextRange::empty(end),
                inserted: TextSize::ZERO,
            },
            invalidated: vec![TextRange::new(TextSize::ZERO, TextSize::from(u32::MAX))],
        }
    }

    /// Makes the nodes inside `scopes`, ranges of the old text, unrelocatable: values cached
    /// for them or referring to them are dropped. A change of a local item invalidates the
    /// body of the function containing it this way, since the item is visible in the whole
    /// body.
    pub fn with_invalidated_scopes(mut self, scopes: Vec<TextRange>) -> TreeRelocation {
        self.invalidated = scopes;
        self
    }

    fn is_invalidated(&self, range: TextRange) -> bool {
        self.invalidated
            .iter()
            .any(|scope| scope.contains_range(range))
    }

    pub fn tree_id(&self) -> TreeId {
        self.tree_id
    }

    /// The root of the tree the nodes move to.
    pub fn new_root(&self) -> &SyntaxNode {
        &self.new_root
    }

    /// Whether the node `key` moves to the new tree rather than staying where it is.
    pub fn moves(&self, key: NodeKey) -> bool {
        match &self.kind {
            RelocationKind::Edit { .. } => key.tree_id == self.tree_id,
            RelocationKind::Copy { moved } => {
                key.tree_id == self.tree_id && moved.contains_key(&key.ptr)
            }
        }
    }

    /// The range of the new text that holds the text of `range` of the old text: `range`
    /// itself before the change, shifted after it, grown or shrunk if it strictly contains
    /// the change. `None` if the change touches `range` otherwise.
    fn relocate_range(
        changed: TextRange,
        inserted: TextSize,
        range: TextRange,
    ) -> Option<TextRange> {
        if range.end() < changed.start() {
            Some(range)
        } else if range.start() > changed.end() {
            Some(TextRange::new(
                range.start() - changed.end() + changed.start() + inserted,
                range.end() - changed.end() + changed.start() + inserted,
            ))
        } else if range.start() < changed.start() && changed.end() < range.end() {
            Some(TextRange::new(
                range.start(),
                range.end() - changed.end() + changed.start() + inserted,
            ))
        } else {
            None
        }
    }

    /// The range of the new text that holds the text of `range` of the old text, or `None` if
    /// the change touched the range or invalidated it. Text ranges don't carry over to a copy.
    pub fn relocate_text_range(&self, range: TextRange) -> Option<TextRange> {
        match self.kind {
            RelocationKind::Edit { changed, inserted } if !self.is_invalidated(range) => {
                Self::relocate_range(changed, inserted, range)
            }
            _ => None,
        }
    }

    /// The node of the new tree the node `ptr` points to in the old tree corresponds to, or
    /// `None` if the change touched the node or invalidated it.
    pub fn relocate_ptr(&self, ptr: SyntaxNodePtr) -> Option<SyntaxNode> {
        if self.is_invalidated(ptr.range) {
            return None;
        }
        match &self.kind {
            &RelocationKind::Edit { changed, inserted } => {
                let ptr = SyntaxNodePtr {
                    raw_kind: ptr.raw_kind,
                    range: Self::relocate_range(changed, inserted, ptr.range)?,
                };
                resolve(&self.new_root, ptr)
            }
            RelocationKind::Copy { moved } => moved.get(&ptr).cloned(),
        }
    }

    /// Whether the nodes of `tree_id`, a tree other than the relocated one, stay valid.
    fn keeps_tree(&self, tree_id: TreeId) -> bool {
        match self.kind {
            RelocationKind::Edit { .. } => tree_id != self.tree_id && tree_id.is_physical(),
            RelocationKind::Copy { .. } => true,
        }
    }

    /// The key of the node of the new tree `key` corresponds to, or `None` if the change
    /// touched the node. Keys of ephemeral trees can't be relocated after an edit, since
    /// their trees may depend on the changed file.
    pub fn relocate_key(&self, key: NodeKey) -> Option<NodeKey> {
        if self.moves(key) {
            Some(self.relocate_ptr(key.ptr)?.node_key())
        } else if key.tree_id == self.tree_id || self.keeps_tree(key.tree_id) {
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
            let ptr = SyntaxNodePtr::new(node);
            return match self.kind {
                RelocationKind::Edit { .. } => self.relocate_ptr(ptr),
                RelocationKind::Copy { .. } => {
                    Some(self.relocate_ptr(ptr).unwrap_or_else(|| node.clone()))
                }
            };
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
        let RelocationKind::Edit { changed, inserted } = self.kind else {
            return None;
        };
        if key.tree_id != self.tree_id {
            return None;
        }
        let range = key.ptr.range;
        if range.end() >= changed.start() && range.start() <= changed.end() {
            return None;
        }
        if self.is_invalidated(range) {
            return None;
        }
        let ptr = SyntaxNodePtr {
            raw_kind: key.ptr.raw_kind,
            range: Self::relocate_range(changed, inserted, range)?,
        };
        let old = key.ptr.to_green(&self.old_root)?;
        let new = ptr.to_green(&self.new_root)?;
        (old == new).then(|| NodeKey::new(self.new_root.tree_id(), ptr))
    }
}

thread_local! {
    /// The resolver of the pointers of the tree values are relocated to on this thread, see
    /// [`with_resolver`].
    static RESOLVER: RefCell<Option<PtrResolver>> = const { RefCell::new(None) };
}

/// Runs `f`, which relocates values to the tree of `root`, resolving their pointers with one
/// [`PtrResolver`]: the nodes of a value are mostly close to each other.
pub(crate) fn with_resolver<T>(root: &SyntaxNode, f: impl FnOnce() -> T) -> T {
    let previous = RESOLVER.replace(Some(PtrResolver::new(root)));
    let result = f();
    RESOLVER.set(previous);
    result
}

fn resolve(root: &SyntaxNode, ptr: SyntaxNodePtr) -> Option<SyntaxNode> {
    RESOLVER.with_borrow_mut(|resolver| match resolver {
        Some(resolver) if resolver.root() == root => resolver.resolve(ptr),
        _ => ptr.to_node(root),
    })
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

#[cfg(test)]
mod tests {
    use rover_syntax::parser::parse_file;

    use super::*;

    #[test]
    fn dropping_relocations_drop_the_nodes_of_every_version_of_their_file() {
        let old = parse_file("fn a() {}\nfn b() {}\n", FileId(1)).syntax_node();
        let new = parse_file("fn a() { 1 }\nfn b() {}\n", FileId(1)).syntax_node();
        let other = parse_file("fn c() {}\n", FileId(2)).syntax_node();
        let relocation = TreeRelocation::dropping(new.clone());
        for root in [&old, &new] {
            for item in root.children() {
                assert!(item.relocate(&relocation).is_none());
                assert!(item.node_key().relocate(&relocation).is_none());
            }
        }
        let item = other.first_child().unwrap();
        assert!(item.relocate(&relocation).as_ref() == Some(&item));
        assert_eq!(item.node_key().relocate(&relocation), Some(item.node_key()));
    }
}
