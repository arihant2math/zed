use std::any::Any;
use std::fmt;
use std::iter;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use parking_lot::Mutex;
use rover_base::ids::{FileId, StubId, TreeId};
use rover_base::text::{TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::ptr::{NodeKey, SyntaxNodePtr};
use rover_syntax::red::SyntaxNode;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::persistent::{
    ByteReader, ByteWriter, LoadMetrics, LoadMetricsRecorder, PersistentCache, content_hash,
};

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
    /// The id of the parent, or [`StubNodeData::NO_PARENT`] for the root.
    parent: u32,
    pub children_start: u32,
    pub children_len: u32,
}

impl StubNodeData {
    const NO_PARENT: u32 = u32::MAX;

    pub fn new(
        ptr: SyntaxNodePtr,
        parent: Option<StubId>,
        children_start: u32,
        children_len: u32,
    ) -> StubNodeData {
        let parent = parent.map_or(StubNodeData::NO_PARENT, |it| {
            debug_assert_ne!(it.0, StubNodeData::NO_PARENT);
            it.0
        });
        StubNodeData {
            ptr,
            parent,
            children_start,
            children_len,
        }
    }

    pub fn parent(&self) -> Option<StubId> {
        (self.parent != StubNodeData::NO_PARENT).then_some(StubId(self.parent))
    }

    pub fn kind(&self) -> RawSyntaxKind {
        self.ptr.raw_kind
    }

    pub fn children(&self) -> impl DoubleEndedIterator<Item = StubId> + ExactSizeIterator + use<> {
        (self.children_start..self.children_start + self.children_len).map(StubId)
    }
}

/// The data a stub builder attaches to each stub of a [`StubTree`].
pub trait StubPayload: PartialEq + Send + Sync + 'static {
    /// Whether the payload carries no data specific to its stub, like the payloads of stubs
    /// that only mark a syntax node. A tree stores equal shareable payloads once.
    fn is_shareable(&self) -> bool {
        false
    }
}

impl StubPayload for () {
    fn is_shareable(&self) -> bool {
        true
    }
}

impl StubPayload for SmolStr {}

/// The payloads of the stubs of a tree.
struct PayloadStore<P> {
    values: Vec<P>,
    /// The index in `values` of the payload of each stub, by [`StubId`].
    indices: Box<[u32]>,
}

impl<P: StubPayload> PayloadStore<P> {
    /// The number of distinct shareable payloads looked up before storing another one. Trees
    /// have few of them, so a linear search is enough.
    const MAX_SHARED: usize = 64;

    /// Stores the payloads of the `len` stubs of a tree in `StubId` order.
    fn new(len: usize, payloads: impl IntoIterator<Item = P>) -> PayloadStore<P> {
        let mut values = Vec::new();
        let mut indices = Vec::with_capacity(len);
        let mut shared: Vec<u32> = Vec::new();
        for payload in payloads {
            let found = if payload.is_shareable() {
                shared
                    .iter()
                    .copied()
                    .find(|&index| values[index as usize] == payload)
            } else {
                None
            };
            let index = found.unwrap_or_else(|| {
                let index = values.len() as u32;
                if payload.is_shareable() && shared.len() < Self::MAX_SHARED {
                    shared.push(index);
                }
                values.push(payload);
                index
            });
            indices.push(index);
        }
        values.shrink_to_fit();
        PayloadStore {
            values,
            indices: indices.into_boxed_slice(),
        }
    }
}

/// The payloads of the stubs of a [`StubTree`], indexed by [`StubId`].
pub struct StubPayloads<'a, P> {
    store: &'a PayloadStore<P>,
}

impl<'a, P> StubPayloads<'a, P> {
    pub fn len(&self) -> usize {
        self.store.indices.len()
    }

    pub fn is_empty(&self) -> bool {
        self.store.indices.is_empty()
    }

    pub fn get(&self, id: StubId) -> Option<&'a P> {
        let index = *self.store.indices.get(id.0 as usize)?;
        Some(&self.store.values[index as usize])
    }

    /// The payloads in `StubId` order.
    pub fn iter(&self) -> StubPayloadsIter<'a, P> {
        StubPayloadsIter {
            values: &self.store.values,
            indices: self.store.indices.iter(),
        }
    }
}

impl<P> Clone for StubPayloads<'_, P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P> Copy for StubPayloads<'_, P> {}

impl<P: PartialEq> PartialEq for StubPayloads<'_, P> {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl<P: fmt::Debug> fmt::Debug for StubPayloads<'_, P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<'a, P> IntoIterator for StubPayloads<'a, P> {
    type Item = &'a P;
    type IntoIter = StubPayloadsIter<'a, P>;

    fn into_iter(self) -> StubPayloadsIter<'a, P> {
        self.iter()
    }
}

/// The iterator of [`StubPayloads::iter`].
pub struct StubPayloadsIter<'a, P> {
    values: &'a [P],
    indices: std::slice::Iter<'a, u32>,
}

impl<'a, P> Iterator for StubPayloadsIter<'a, P> {
    type Item = &'a P;

    fn next(&mut self) -> Option<&'a P> {
        let index = *self.indices.next()?;
        Some(&self.values[index as usize])
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.indices.size_hint()
    }
}

impl<P> DoubleEndedIterator for StubPayloadsIter<'_, P> {
    fn next_back(&mut self) -> Option<Self::Item> {
        let index = *self.indices.next_back()?;
        Some(&self.values[index as usize])
    }
}

impl<P> ExactSizeIterator for StubPayloadsIter<'_, P> {}

/// The declaration-level skeleton of a file: a breadth-first arena of [`StubNodeData`] whose
/// root (the file stub) is `StubId(0)`, plus one payload per node of a type chosen by the stub
/// builder.
pub struct StubTree {
    nodes: Vec<StubNodeData>,
    /// Built on the first [`StubTree::find`]: most trees are only traversed.
    by_ptr: OnceLock<FxHashMap<SyntaxNodePtr, StubId>>,
    /// A `PayloadStore` of the payload type.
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
        self.node(id).parent()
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
        self.by_ptr
            .get_or_init(|| {
                let mut by_ptr =
                    FxHashMap::with_capacity_and_hasher(self.nodes.len(), Default::default());
                for (index, node) in self.nodes.iter().enumerate() {
                    by_ptr.entry(node.ptr).or_insert(StubId(index as u32));
                }
                by_ptr
            })
            .get(&ptr)
            .copied()
    }

    /// All payloads, indexed by `StubId`, if they have type `P`.
    pub fn payloads<P: 'static>(&self) -> Option<StubPayloads<'_, P>> {
        let store = self.payloads.downcast_ref::<PayloadStore<P>>()?;
        Some(StubPayloads { store })
    }

    pub fn payload<P: 'static>(&self, id: StubId) -> Option<&P> {
        self.payloads::<P>()?.get(id)
    }

    /// Rebuilds a tree from the [`StubTree::nodes`] and [`StubTree::payloads`] of a tree, e.g.
    /// decoded from a [`PersistentCache`]. `None` unless `nodes` is a breadth-first arena like
    /// the ones [`StubTreeBuilder::finish`] lays out, with one payload per node.
    pub fn from_parts<P: StubPayload>(
        nodes: Vec<StubNodeData>,
        payloads: impl IntoIterator<Item = P>,
    ) -> Option<StubTree> {
        if nodes.is_empty() || nodes[0].parent().is_some() {
            return None;
        }
        let mut next_child = 1u32;
        for (index, node) in nodes.iter().enumerate() {
            if node.children_start != next_child {
                return None;
            }
            next_child = next_child.checked_add(node.children_len)?;
            let parent = Some(StubId(index as u32));
            let children = nodes.get(node.children_start as usize..next_child as usize)?;
            if children.iter().any(|child| child.parent() != parent) {
                return None;
            }
        }
        if next_child as usize != nodes.len() {
            return None;
        }
        let payloads = PayloadStore::new(nodes.len(), payloads.into_iter().take(nodes.len() + 1));
        if payloads.indices.len() != nodes.len() {
            return None;
        }
        Some(StubTree {
            nodes,
            by_ptr: OnceLock::new(),
            payloads: Box::new(payloads),
        })
    }

    /// Encodes the node arena; the parents and the children ranges follow from the
    /// breadth-first layout, so only the pointers and the numbers of children are written.
    pub fn write_nodes(&self, out: &mut ByteWriter) {
        out.write_u32(self.nodes.len() as u32);
        for node in &self.nodes {
            out.write_u32(u32::from(node.ptr.raw_kind.0));
            out.write_u32(u32::from(node.ptr.range.start()));
            out.write_u32(u32::from(node.ptr.range.len()));
            out.write_u32(node.children_len);
        }
    }

    /// Decodes the nodes written by [`StubTree::write_nodes`].
    pub fn read_nodes(input: &mut ByteReader<'_>) -> Option<Vec<StubNodeData>> {
        let len = input.read_u32()? as usize;
        if len > input.remaining() {
            return None;
        }
        let mut nodes: Vec<StubNodeData> = Vec::with_capacity(len);
        let mut next_child = 1u32;
        for _ in 0..len {
            let raw_kind = RawSyntaxKind(u16::try_from(input.read_u32()?).ok()?);
            let start = TextSize::new(input.read_u32()?);
            let range = TextRange::at(start, TextSize::new(input.read_u32()?));
            let children_len = input.read_u32()?;
            nodes.push(StubNodeData::new(
                SyntaxNodePtr { raw_kind, range },
                None,
                next_child,
                children_len,
            ));
            next_child = next_child.checked_add(children_len)?;
        }
        if next_child as usize != len.max(1) {
            return None;
        }
        for index in 0..len {
            for child in nodes[index].children() {
                nodes[child.0 as usize].parent = index as u32;
            }
        }
        Some(nodes)
    }
}

/// Encodes and decodes stub trees together with their payloads, provided by the crate that
/// defines the payload type.
#[derive(Debug, Clone, Copy)]
pub struct StubTreeCodec {
    pub encode: fn(&StubTree, &mut ByteWriter) -> Option<()>,
    pub decode: fn(&mut ByteReader<'_>) -> Option<StubTree>,
}

/// The stubs of library files kept in a [`PersistentCache`] across restarts, keyed by the hash
/// of the file text: library files rarely change, so reopening a workspace decodes their stubs
/// instead of parsing them. Registered with [`crate::RoverDb::set_persistent_stub_cache`].
#[derive(Debug)]
pub struct PersistentStubCache {
    cache: Arc<PersistentCache>,
    codec: StubTreeCodec,
    metrics: LoadMetricsRecorder,
}

impl PersistentStubCache {
    pub fn new(cache: Arc<PersistentCache>, codec: StubTreeCodec) -> PersistentStubCache {
        PersistentStubCache {
            cache,
            codec,
            metrics: LoadMetricsRecorder::default(),
        }
    }

    pub fn cache(&self) -> &Arc<PersistentCache> {
        &self.cache
    }

    /// The stubs built and loaded through the cache; both include hashing the file texts.
    pub fn metrics(&self) -> LoadMetrics {
        self.metrics.get()
    }

    /// The stub tree of a file with `text`, decoded from the cache or built by `build` and
    /// stored in the cache.
    pub fn get_or_build(
        &self,
        text: &str,
        build: impl FnOnce() -> Option<Arc<StubTree>>,
    ) -> Option<Arc<StubTree>> {
        let start = Instant::now();
        let key = content_hash(text.as_bytes());
        if let Some(stub) = self.cache.get(key, |bytes| self.decode(bytes)) {
            self.metrics.loaded(start);
            return stub;
        }
        let stub = build();
        self.metrics.computed(start);
        if let Some(bytes) = self.encode(stub.as_deref()) {
            self.cache.insert(key, bytes);
        }
        stub
    }

    /// `None` stubs (files without stubs) are cached too.
    fn encode(&self, stub: Option<&StubTree>) -> Option<Vec<u8>> {
        let mut out = ByteWriter::new();
        out.write_bool(stub.is_some());
        if let Some(stub) = stub {
            (self.codec.encode)(stub, &mut out)?;
        }
        Some(out.finish())
    }

    fn decode(&self, bytes: &[u8]) -> Option<Option<Arc<StubTree>>> {
        let mut input = ByteReader::new(bytes);
        if !input.read_bool()? {
            return input.is_empty().then_some(None);
        }
        let stub = (self.codec.decode)(&mut input)?;
        input.is_empty().then(|| Some(Arc::new(stub)))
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
            && (Arc::ptr_eq(cached_text, text) || **cached_text == **text)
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

impl<P: StubPayload> StubTreeBuilder<P> {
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
            nodes.push(StubNodeData::new(
                self.nodes[old].ptr,
                self.nodes[old].parent.map(|parent| StubId(new_ids[parent])),
                children_start,
                children[old].len() as u32,
            ));
            cursor += 1;
        }
        let mut pending: Vec<Option<P>> = self
            .nodes
            .into_iter()
            .map(|node| Some(node.payload))
            .collect();
        let payloads = PayloadStore::new(
            order.len(),
            order.iter().map(|&old| {
                pending[old]
                    .take()
                    .expect("invariant: every node is laid out exactly once")
            }),
        );
        StubTree {
            nodes,
            by_ptr: OnceLock::new(),
            payloads: Box::new(payloads),
        }
    }
}

#[cfg(test)]
mod tests {
    use rover_base::stdext::HashCode;
    use rover_base::text::{TextRange, TextSize};

    use super::*;

    impl StubPayload for &'static str {}

    impl StubPayload for u8 {}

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
    fn node_size() {
        assert_eq!(size_of::<StubNodeData>(), 24);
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

    fn encode_names(tree: &StubTree, out: &mut ByteWriter) -> Option<()> {
        tree.write_nodes(out);
        for name in tree.payloads::<&'static str>()? {
            out.write_str(name);
        }
        Some(())
    }

    fn decode_names(input: &mut ByteReader<'_>) -> Option<StubTree> {
        let nodes = StubTree::read_nodes(input)?;
        let names = ["file", "a", "b", "a1", "a2", "b1"];
        let payloads = (0..nodes.len())
            .map(|_| {
                let name = input.read_str()?;
                names.into_iter().find(|it| *it == name)
            })
            .collect::<Option<Vec<&'static str>>>()?;
        StubTree::from_parts(nodes, payloads)
    }

    const NAMES_CODEC: StubTreeCodec = StubTreeCodec {
        encode: encode_names,
        decode: decode_names,
    };

    #[test]
    fn nodes_round_trip() {
        let tree = sample();
        let mut out = ByteWriter::new();
        encode_names(&tree, &mut out).unwrap();
        let bytes = out.finish();
        let decoded = decode_names(&mut ByteReader::new(&bytes)).unwrap();
        assert_eq!(decoded.nodes(), tree.nodes());
        assert_eq!(
            decoded.payloads::<&'static str>(),
            tree.payloads::<&'static str>()
        );
        assert_eq!(decoded.find(ptr(3, 60, 70)), tree.find(ptr(3, 60, 70)));

        let mut truncated = ByteReader::new(&bytes[..bytes.len() / 2]);
        assert!(decode_names(&mut truncated).is_none());
    }

    #[test]
    fn from_parts_rejects_inconsistent_arenas() {
        let tree = sample();
        let nodes = tree.nodes().to_vec();
        let payloads = || vec![0u8; nodes.len()];
        assert!(StubTree::from_parts(nodes.clone(), payloads()).is_some());
        assert!(StubTree::from_parts(nodes.clone(), vec![0u8]).is_none());
        assert!(StubTree::from_parts(nodes.clone(), vec![0u8; nodes.len() + 1]).is_none());
        assert!(StubTree::from_parts(Vec::new(), Vec::<u8>::new()).is_none());
        let mut wrong_parent = nodes.clone();
        wrong_parent[3].parent = 2;
        assert!(StubTree::from_parts(wrong_parent, payloads()).is_none());
        let mut wrong_children = nodes.clone();
        wrong_children[1].children_len = 3;
        assert!(StubTree::from_parts(wrong_children, payloads()).is_none());
    }

    #[derive(Debug, PartialEq)]
    enum Mark {
        Marker(bool),
        Named(&'static str),
    }

    impl StubPayload for Mark {
        fn is_shareable(&self) -> bool {
            matches!(self, Mark::Marker(_))
        }
    }

    #[test]
    fn equal_shareable_payloads_are_stored_once() {
        let mut builder = StubTreeBuilder::new(ptr(0, 0, 100), Mark::Marker(false));
        builder.start_node(ptr(1, 0, 40), Mark::Named("a"));
        builder.leaf(ptr(2, 5, 10), Mark::Marker(true));
        builder.leaf(ptr(2, 20, 30), Mark::Marker(false));
        builder.finish_node();
        builder.leaf(ptr(1, 50, 90), Mark::Named("a"));
        builder.leaf(ptr(1, 90, 95), Mark::Marker(true));
        let tree = builder.finish();
        let payloads = tree.payloads::<Mark>().unwrap();
        assert_eq!(
            payloads.iter().collect::<Vec<_>>(),
            [
                &Mark::Marker(false),
                &Mark::Named("a"),
                &Mark::Named("a"),
                &Mark::Marker(true),
                &Mark::Marker(true),
                &Mark::Marker(false),
            ]
        );
        assert_eq!(payloads.store.values.len(), 4);
        assert_eq!(tree.payload::<Mark>(StubId(4)), Some(&Mark::Marker(true)));
        assert_eq!(tree.payload::<Mark>(StubId(6)), None);
    }

    #[test]
    fn persistent_stub_cache_survives_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let fingerprint = HashCode::compute("v1");
        let open = || {
            PersistentStubCache::new(
                Arc::new(PersistentCache::open(dir.path(), "stubs", fingerprint)),
                NAMES_CODEC,
            )
        };
        let cache = open();
        let built = cache.get_or_build("fn a() {}", || Some(Arc::new(sample())));
        assert!(built.is_some());
        assert!(cache.get_or_build("// nothing", || None).is_none());
        assert!(cache.cache().save().unwrap());

        let reopened = open();
        let decoded = reopened
            .get_or_build("fn a() {}", || panic!("must be persisted"))
            .unwrap();
        assert_eq!(decoded.nodes(), sample().nodes());
        assert_eq!(decoded.payload::<&'static str>(StubId(5)), Some(&"b1"));
        assert!(
            reopened
                .get_or_build("// nothing", || panic!("must be persisted"))
                .is_none()
        );
        assert_eq!(reopened.cache().stats().hits, 2);
        assert_eq!((cache.metrics().computed, cache.metrics().loaded), (2, 0));
        assert_eq!(
            (reopened.metrics().computed, reopened.metrics().loaded),
            (0, 2)
        );
    }
}
