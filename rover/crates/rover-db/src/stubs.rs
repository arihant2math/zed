use std::any::Any;
use std::fmt;
use std::iter;
use std::sync::Arc;

use parking_lot::Mutex;
use rover_base::ids::{FileId, StubId, TreeId};
use rover_base::vfs::VfsPath;
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::ptr::{NodeKey, SyntaxNodePtr};
use rover_syntax::red::SyntaxNode;
use rustc_hash::FxHashMap;

/// Builds the stub tree of a parsed Rust file, or `None` if the file has no stubs. Registered
/// by `rover-core` with [`crate::RoverDb::set_stub_builder`].
pub type StubBuilderFn = dyn Fn(FileId, &SyntaxNode) -> Option<StubTree> + Send + Sync;

/// Provides the stub tree of a file from its path and text without parsing it, if it was built
/// before, `PrebuiltStubsProvider`. Registered with
/// [`crate::RoverDb::set_prebuilt_stubs_provider`].
pub type PrebuiltStubsFn = dyn Fn(&VfsPath, &str) -> Option<Arc<StubTree>> + Send + Sync;

/// A node of a [`StubTree`]. The children of a node are the contiguous id range
/// `children_start..children_start + children_len`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StubNodeData {
    /// The syntax node the stub was built from, which makes stub-backed and AST-backed handles
    /// of the same node share one `NodeKey`.
    pub ptr: SyntaxNodePtr,
    pub parent: Option<StubId>,
    pub children_start: u32,
    pub children_len: u32,
}

impl StubNodeData {
    pub fn kind(&self) -> RawSyntaxKind {
        self.ptr.raw_kind
    }

    pub fn children(&self) -> impl DoubleEndedIterator<Item = StubId> + ExactSizeIterator + use<> {
        (self.children_start..self.children_start + self.children_len).map(StubId)
    }
}

/// The declaration-level skeleton of a file: a breadth-first arena of [`StubNodeData`] whose
/// root (the file stub) is `StubId(0)`, plus one payload per node of a type chosen by the stub
/// builder.
pub struct StubTree {
    nodes: Vec<StubNodeData>,
    by_ptr: FxHashMap<SyntaxNodePtr, StubId>,
    payloads: Box<dyn Any + Send + Sync>,
}

impl StubTree {
    pub const ROOT: StubId = StubId(0);

    pub fn root(&self) -> StubId {
        StubTree::ROOT
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn nodes(&self) -> &[StubNodeData] {
        &self.nodes
    }

    pub fn node(&self, id: StubId) -> &StubNodeData {
        &self.nodes[id.0 as usize]
    }

    pub fn get(&self, id: StubId) -> Option<&StubNodeData> {
        self.nodes.get(id.0 as usize)
    }

    pub fn kind(&self, id: StubId) -> RawSyntaxKind {
        self.node(id).kind()
    }

    pub fn ptr(&self, id: StubId) -> SyntaxNodePtr {
        self.node(id).ptr
    }

    pub fn node_key(&self, file_id: FileId, id: StubId) -> NodeKey {
        NodeKey::new(TreeId::from_file(file_id), self.ptr(id))
    }

    pub fn parent(&self, id: StubId) -> Option<StubId> {
        self.node(id).parent
    }

    pub fn children(
        &self,
        id: StubId,
    ) -> impl DoubleEndedIterator<Item = StubId> + ExactSizeIterator + use<> {
        self.node(id).children()
    }

    pub fn children_of_kind(
        &self,
        id: StubId,
        kind: RawSyntaxKind,
    ) -> impl Iterator<Item = StubId> + '_ {
        self.children(id)
            .filter(move |&child| self.kind(child) == kind)
    }

    /// `id` and its ancestors, innermost first.
    pub fn ancestors(&self, id: StubId) -> impl Iterator<Item = StubId> + '_ {
        iter::successors(Some(id), |&it| self.parent(it))
    }

    /// `id` and its descendants in preorder.
    pub fn descendants(&self, id: StubId) -> impl Iterator<Item = StubId> + '_ {
        let mut stack = vec![id];
        iter::from_fn(move || {
            let next = stack.pop()?;
            stack.extend(self.children(next).rev());
            Some(next)
        })
    }

    /// The stub built from the node `ptr` points to. Among nested stubs with equal pointers the
    /// outermost one is returned, like [`SyntaxNodePtr::to_node`] does.
    pub fn find(&self, ptr: SyntaxNodePtr) -> Option<StubId> {
        self.by_ptr.get(&ptr).copied()
    }

    /// All payloads, indexed by `StubId`, if they have type `P`.
    pub fn payloads<P: 'static>(&self) -> Option<&[P]> {
        self.payloads.downcast_ref::<Vec<P>>().map(Vec::as_slice)
    }

    pub fn payload<P: 'static>(&self, id: StubId) -> Option<&P> {
        self.payloads::<P>()?.get(id.0 as usize)
    }
}

impl fmt::Debug for StubTree {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StubTree")
            .field("nodes", &self.nodes)
            .finish_non_exhaustive()
    }
}

/// The last stub tree built for each file path together with the text it was built from, shared
/// by every database that registers the cache. The counterpart of IntelliJ's persistent stub
/// storage: files whose text did not change, such as the standard library opened by many
/// projects, are parsed and stubbed only once. The trees must depend on the text alone. Once
/// the cached texts exceed the capacity, the cache starts over.
pub struct SharedStubCache {
    capacity: usize,
    entries: Mutex<SharedStubEntries>,
}

#[derive(Default)]
struct SharedStubEntries {
    by_path: FxHashMap<VfsPath, (Arc<str>, Option<Arc<StubTree>>)>,
    text_len: usize,
}

impl SharedStubCache {
    /// A cache holding stubs of at most `capacity` bytes of file text.
    pub fn new(capacity: usize) -> SharedStubCache {
        SharedStubCache {
            capacity,
            entries: Mutex::default(),
        }
    }

    /// The cached stub tree of the file at `path` if it was built from `text`, otherwise the one
    /// `build` makes, which replaces it.
    pub fn get_or_build(
        &self,
        path: &VfsPath,
        text: &Arc<str>,
        build: impl FnOnce() -> Option<Arc<StubTree>>,
    ) -> Option<Arc<StubTree>> {
        if let Some((cached_text, stub)) = self.entries.lock().by_path.get(path)
            && **cached_text == **text
        {
            return stub.clone();
        }
        let stub = build();
        let mut entries = self.entries.lock();
        let replaced = entries
            .by_path
            .insert(path.clone(), (text.clone(), stub.clone()));
        entries.text_len += text.len();
        if let Some((replaced_text, _)) = replaced {
            entries.text_len -= replaced_text.len();
        }
        if entries.text_len > self.capacity {
            *entries = SharedStubEntries::default();
        }
        stub
    }
}

impl fmt::Debug for SharedStubCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let entries = self.entries.lock();
        f.debug_struct("SharedStubCache")
            .field("capacity", &self.capacity)
            .field("files", &entries.by_path.len())
            .field("text_len", &entries.text_len)
            .finish()
    }
}

struct PendingNode<P> {
    ptr: SyntaxNodePtr,
    parent: Option<usize>,
    payload: P,
}

/// Builds a [`StubTree`] from a depth-first walk of a syntax tree.
pub struct StubTreeBuilder<P> {
    nodes: Vec<PendingNode<P>>,
    stack: Vec<usize>,
}

impl<P: Send + Sync + 'static> StubTreeBuilder<P> {
    /// Starts a tree whose root is the file stub.
    pub fn new(root: SyntaxNodePtr, payload: P) -> StubTreeBuilder<P> {
        StubTreeBuilder {
            nodes: vec![PendingNode {
                ptr: root,
                parent: None,
                payload,
            }],
            stack: vec![0],
        }
    }

    /// Opens a child of the innermost open node.
    pub fn start_node(&mut self, ptr: SyntaxNodePtr, payload: P) {
        let parent = self.stack.last().copied();
        self.nodes.push(PendingNode {
            ptr,
            parent,
            payload,
        });
        self.stack.push(self.nodes.len() - 1);
    }

    /// Closes the innermost open node.
    pub fn finish_node(&mut self) {
        if self.stack.len() > 1 {
            self.stack.pop();
        } else {
            tracing::error!("unbalanced StubTreeBuilder::finish_node");
        }
    }

    /// Adds a child without children of its own.
    pub fn leaf(&mut self, ptr: SyntaxNodePtr, payload: P) {
        self.start_node(ptr, payload);
        self.finish_node();
    }

    /// Lays the nodes out breadth first, so that siblings are contiguous.
    pub fn finish(self) -> StubTree {
        let mut children: Vec<Vec<usize>> = (0..self.nodes.len()).map(|_| Vec::new()).collect();
        for (index, node) in self.nodes.iter().enumerate() {
            if let Some(parent) = node.parent {
                children[parent].push(index);
            }
        }
        let mut order = Vec::with_capacity(self.nodes.len());
        order.push(0usize);
        let mut new_ids = vec![0u32; self.nodes.len()];
        let mut nodes = Vec::with_capacity(self.nodes.len());
        let mut cursor = 0;
        while cursor < order.len() {
            let old = order[cursor];
            new_ids[old] = cursor as u32;
            let children_start = order.len() as u32;
            order.extend_from_slice(&children[old]);
            nodes.push(StubNodeData {
                ptr: self.nodes[old].ptr,
                parent: self.nodes[old].parent.map(|parent| StubId(new_ids[parent])),
                children_start,
                children_len: children[old].len() as u32,
            });
            cursor += 1;
        }
        let mut by_ptr = FxHashMap::default();
        for (index, node) in nodes.iter().enumerate() {
            by_ptr.entry(node.ptr).or_insert(StubId(index as u32));
        }
        let mut pending: Vec<Option<P>> = self
            .nodes
            .into_iter()
            .map(|node| Some(node.payload))
            .collect();
        let payloads: Vec<P> = order
            .iter()
            .map(|&old| {
                pending[old]
                    .take()
                    .expect("invariant: every node is laid out exactly once")
            })
            .collect();
        StubTree {
            nodes,
            by_ptr,
            payloads: Box::new(payloads),
        }
    }
}

#[cfg(test)]
mod tests {
    use rover_base::text::{TextRange, TextSize};

    use super::*;

    fn ptr(kind: u16, start: u32, end: u32) -> SyntaxNodePtr {
        SyntaxNodePtr {
            raw_kind: RawSyntaxKind(kind),
            range: TextRange::new(TextSize::new(start), TextSize::new(end)),
        }
    }

    /// file { a { a1, a2 }, b { b1 } }
    fn sample() -> StubTree {
        let mut builder = StubTreeBuilder::new(ptr(0, 0, 100), "file");
        builder.start_node(ptr(1, 0, 40), "a");
        builder.leaf(ptr(2, 5, 10), "a1");
        builder.leaf(ptr(2, 20, 30), "a2");
        builder.finish_node();
        builder.start_node(ptr(1, 50, 90), "b");
        builder.leaf(ptr(3, 60, 70), "b1");
        builder.finish_node();
        builder.finish()
    }

    fn name(tree: &StubTree, id: StubId) -> &'static str {
        tree.payload::<&'static str>(id).copied().unwrap()
    }

    #[test]
    fn breadth_first_layout() {
        let tree = sample();
        assert_eq!(tree.len(), 6);
        let names: Vec<_> = (0..6).map(|it| name(&tree, StubId(it))).collect();
        assert_eq!(names, ["file", "a", "b", "a1", "a2", "b1"]);
        let root_children: Vec<_> = tree.children(tree.root()).collect();
        assert_eq!(root_children, [StubId(1), StubId(2)]);
        let a_children: Vec<_> = tree.children(StubId(1)).map(|it| name(&tree, it)).collect();
        assert_eq!(a_children, ["a1", "a2"]);
        assert_eq!(tree.parent(StubId(5)), Some(StubId(2)));
        assert_eq!(tree.parent(tree.root()), None);
    }

    #[test]
    fn traversal_and_lookup() {
        let tree = sample();
        let preorder: Vec<_> = tree
            .descendants(tree.root())
            .map(|it| name(&tree, it))
            .collect();
        assert_eq!(preorder, ["file", "a", "a1", "a2", "b", "b1"]);
        let b1 = tree.find(ptr(3, 60, 70)).unwrap();
        let ancestors: Vec<_> = tree.ancestors(b1).map(|it| name(&tree, it)).collect();
        assert_eq!(ancestors, ["b1", "b", "file"]);
        assert_eq!(tree.find(ptr(3, 0, 1)), None);
        let leaves: Vec<_> = tree
            .children_of_kind(StubId(1), RawSyntaxKind(2))
            .map(|it| name(&tree, it))
            .collect();
        assert_eq!(leaves, ["a1", "a2"]);
        assert_eq!(
            tree.node_key(FileId(7), b1),
            NodeKey::new(TreeId::from_file(FileId(7)), ptr(3, 60, 70))
        );
        assert!(tree.payloads::<u32>().is_none());
    }

    #[test]
    fn shared_cache_reuses_trees_of_unchanged_texts() {
        let cache = SharedStubCache::new(1 << 20);
        let path = VfsPath::new_memory("/lib.rs");
        let text: Arc<str> = Arc::from("fn a() {}");
        let first = cache.get_or_build(&path, &text, || Some(Arc::new(sample())));
        let same_text: Arc<str> = Arc::from("fn a() {}");
        let again = cache.get_or_build(&path, &same_text, || panic!("must be cached"));
        assert!(Arc::ptr_eq(
            first.as_ref().unwrap(),
            again.as_ref().unwrap()
        ));
        let changed: Arc<str> = Arc::from("fn b() {}");
        assert!(cache.get_or_build(&path, &changed, || None).is_none());
        assert!(
            cache
                .get_or_build(&path, &changed, || panic!("must be cached"))
                .is_none()
        );
        let built = cache.get_or_build(&path, &text, || Some(Arc::new(sample())));
        assert!(!Arc::ptr_eq(
            first.as_ref().unwrap(),
            built.as_ref().unwrap()
        ));
    }

    #[test]
    fn shared_cache_starts_over_when_full() {
        let cache = SharedStubCache::new(4);
        let text: Arc<str> = Arc::from("abc");
        cache.get_or_build(&VfsPath::new_memory("/a.rs"), &text, || None);
        cache.get_or_build(&VfsPath::new_memory("/b.rs"), &text, || None);
        let mut rebuilt = false;
        cache.get_or_build(&VfsPath::new_memory("/a.rs"), &text, || {
            rebuilt = true;
            None
        });
        assert!(rebuilt);
    }
}
