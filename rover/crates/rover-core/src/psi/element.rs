//! The core of the PSI layer: [`PsiNode`], a handle to a Rust syntax node that is backed either
//! by a stub or by the syntax tree (IntelliJ's `StubBasedPsiElementBase`), the [`PsiElement`] and
//! [`RsElement`] interfaces, and the closed sets of polymorphic PSI elements.
//!
//! Handles compare and hash by [`NodeKey`] only, so a stub-backed and an AST-backed handle of
//! the same node are always equal.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::iter;
use std::sync::Arc;

use parking_lot::Mutex;
use rustc_hash::FxHashMap;

use rover_base::ids::{FileId, StubId, TreeId};
use rover_base::text::TextRange;
use rover_base::user_data::Key;
use rover_db::RoverDb;
use rover_db::relocate::{Relocate, TreeRelocation};
use rover_db::stubs::{StubNodeData, StubTree};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::{SyntaxKind, nodes};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::ptr::{NodeKey, SyntaxNodePtr};
use rover_syntax::red::{SyntaxNode, TreeOrigin};
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::RS_ITEMS;

use crate::doc::psi as doc;
use crate::macros::memory_expansion_files::MemoryExpansionFiles;
use crate::psi::completion_utils::original_or_self;
use crate::psi::rs_code_fragment::RsCodeFragment;
use crate::psi::rs_file::RsFileBase;

pub use rover_syntax::parser::RsFile as RsFileNode;

/// Any syntax node, the untyped view used where IntelliJ works with a plain `PsiElement`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsNode(SyntaxNode);

impl AstNode for RsNode {
    fn can_cast(_kind: RawSyntaxKind) -> bool {
        true
    }

    fn cast(syntax: SyntaxNode) -> Option<RsNode> {
        Some(RsNode(syntax))
    }

    fn syntax(&self) -> &SyntaxNode {
        &self.0
    }
}

impl From<SyntaxNode> for RsNode {
    fn from(syntax: SyntaxNode) -> RsNode {
        RsNode(syntax)
    }
}

/// How a [`PsiNode`] reaches its node.
#[derive(Debug, Clone)]
pub enum PsiNodeRepr<N> {
    /// A node of a loaded syntax tree.
    Ast(N),
    /// The stub `stub_id` of the stub tree of `file_id`, built from the node `ptr` points to.
    Stub {
        file_id: FileId,
        stub_id: StubId,
        ptr: SyntaxNodePtr,
    },
}

/// A handle to a Rust syntax node of type `N`, backed either by a stub or by the syntax tree.
///
/// Stub-backed handles answer everything the stub tree knows (kind, range, stub children and
/// parents, stub payloads) without loading the syntax tree of their file. [`PsiNode::syntax`]
/// loads it, which fails the test when the `AstLoadGuard` of the database forbids it.
#[derive(Clone)]
pub struct PsiNode<N: AstNode>(PsiNodeRepr<N>);

impl<N: AstNode> PsiNode<N> {
    pub fn new(node: N) -> PsiNode<N> {
        PsiNode(PsiNodeRepr::Ast(node))
    }

    /// A handle to the stub `stub_id` of the stub tree of `file_id`, or `None` if `ptr` does
    /// not point to an `N`.
    pub fn from_stub(file_id: FileId, stub_id: StubId, ptr: SyntaxNodePtr) -> Option<PsiNode<N>> {
        N::can_cast(ptr.raw_kind).then_some(PsiNode(PsiNodeRepr::Stub {
            file_id,
            stub_id,
            ptr,
        }))
    }

    pub fn from_stub_tree(file_id: FileId, tree: &StubTree, stub_id: StubId) -> Option<PsiNode<N>> {
        PsiNode::from_stub(file_id, stub_id, tree.get(stub_id)?.ptr)
    }

    /// The node `ptr` points to in the current version of `file_id`, stub-backed whenever the
    /// stub tree of the file has it.
    pub fn from_file_ptr(db: &RoverDb, file_id: FileId, ptr: SyntaxNodePtr) -> Option<PsiNode<N>> {
        if !N::can_cast(ptr.raw_kind) {
            return None;
        }
        if let Some(tree) = db.file_stub(file_id)
            && let Some(stub_id) = tree.find(ptr)
        {
            return PsiNode::from_stub(file_id, stub_id, ptr);
        }
        let root = db.rust_syntax(file_id)?;
        N::cast(ptr.to_node(&root)?).map(PsiNode::new)
    }

    /// The handle of the node of the reparsed tree of an edited file this node corresponds to.
    /// Nodes of the edited file become AST-backed, since its syntax tree is loaded.
    fn relocate_node(&self, relocation: &TreeRelocation) -> Option<PsiNode<N>> {
        let node = match &self.0 {
            PsiNodeRepr::Ast(node) => relocation.relocate_node(node.syntax())?,
            &PsiNodeRepr::Stub {
                file_id,
                stub_id,
                ptr,
            } => {
                let key = NodeKey {
                    tree_id: TreeId::from_file(file_id),
                    ptr,
                };
                if !relocation.moves(key) {
                    return Some(PsiNode(PsiNodeRepr::Stub {
                        file_id,
                        stub_id,
                        ptr,
                    }));
                }
                relocation.relocate_ptr(ptr)?
            }
        };
        N::cast(node).map(PsiNode::new)
    }

    pub fn repr(&self) -> &PsiNodeRepr<N> {
        &self.0
    }

    pub fn into_repr(self) -> PsiNodeRepr<N> {
        self.0
    }

    pub fn is_stub_based(&self) -> bool {
        matches!(self.0, PsiNodeRepr::Stub { .. })
    }

    /// The AST node, if the handle is AST-backed.
    pub fn as_ast(&self) -> Option<&N> {
        match &self.0 {
            PsiNodeRepr::Ast(node) => Some(node),
            PsiNodeRepr::Stub { .. } => None,
        }
    }

    pub fn ptr(&self) -> SyntaxNodePtr {
        match &self.0 {
            PsiNodeRepr::Ast(node) => SyntaxNodePtr::new(node.syntax()),
            PsiNodeRepr::Stub { ptr, .. } => *ptr,
        }
    }

    /// The canonical identity of the node, equal for stub-backed and AST-backed handles.
    pub fn node_key(&self) -> NodeKey {
        match &self.0 {
            PsiNodeRepr::Ast(node) => node.syntax().node_key(),
            PsiNodeRepr::Stub { file_id, ptr, .. } => {
                NodeKey::new(TreeId::from_file(*file_id), *ptr)
            }
        }
    }

    pub fn tree_id(&self) -> TreeId {
        match &self.0 {
            PsiNodeRepr::Ast(node) => node.syntax().tree_id(),
            PsiNodeRepr::Stub { file_id, .. } => TreeId::from_file(*file_id),
        }
    }

    /// The file whose syntax tree the node belongs to, `None` for nodes of non-physical trees
    /// (code fragments, in-memory macro expansions, synthetic trees).
    pub fn file_id(&self) -> Option<FileId> {
        self.tree_id().file_id()
    }

    pub fn raw_kind(&self) -> RawSyntaxKind {
        match &self.0 {
            PsiNodeRepr::Ast(node) => node.syntax().kind(),
            PsiNodeRepr::Stub { ptr, .. } => ptr.raw_kind,
        }
    }

    pub fn kind(&self) -> SyntaxKind {
        rust_kind(self.raw_kind())
    }

    pub fn text_range(&self) -> TextRange {
        match &self.0 {
            PsiNodeRepr::Ast(node) => node.syntax().text_range(),
            PsiNodeRepr::Stub { ptr, .. } => ptr.range,
        }
    }

    /// The text of the node. Stub-backed handles read it from the file text without loading
    /// the syntax tree.
    pub fn text(&self, db: &RoverDb) -> String {
        match &self.0 {
            PsiNodeRepr::Ast(node) => node.syntax().text(),
            PsiNodeRepr::Stub { file_id, ptr, .. } => db
                .file_text(*file_id)
                .and_then(|text| {
                    text.get(std::ops::Range::<usize>::from(ptr.range))
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| self.syntax(db).text()),
        }
    }

    /// The stub of the node, IntelliJ's `greenStub`: the stub the handle is backed by, or the
    /// stub built from the same node of the current file version.
    pub fn stub(&self, db: &RoverDb) -> Option<StubRef> {
        let (file_id, ptr, stub_id) = match &self.0 {
            PsiNodeRepr::Stub {
                file_id,
                stub_id,
                ptr,
            } => (*file_id, *ptr, Some(*stub_id)),
            PsiNodeRepr::Ast(node) => {
                let syntax = node.syntax();
                (
                    syntax.tree_id().file_id()?,
                    SyntaxNodePtr::new(syntax),
                    None,
                )
            }
        };
        let tree = db.file_stub(file_id)?;
        let id = stub_id
            .filter(|&id| tree.get(id).is_some_and(|data| data.ptr == ptr))
            .or_else(|| tree.find(ptr))?;
        Some(StubRef { file_id, tree, id })
    }

    /// The syntax node, loading the syntax tree of a stub-backed handle's file. `None` if the
    /// node no longer exists in the current version of the file.
    pub fn try_syntax(&self, db: &RoverDb) -> Option<SyntaxNode> {
        match &self.0 {
            PsiNodeRepr::Ast(node) => Some(node.syntax().clone()),
            PsiNodeRepr::Stub { file_id, ptr, .. } => ptr.to_node(&db.rust_syntax(*file_id)?),
        }
    }

    /// The syntax node if the syntax tree of the node's file is already loaded. Unlike
    /// [`PsiNode::try_syntax`], this never loads the tree, so it can be used to reach state
    /// that IntelliJ keeps on the PSI element rather than in its AST.
    pub fn loaded_syntax(&self, db: &RoverDb) -> Option<SyntaxNode> {
        match &self.0 {
            PsiNodeRepr::Ast(node) => Some(node.syntax().clone()),
            PsiNodeRepr::Stub { file_id, ptr, .. } => {
                ptr.to_node(&db.loaded_rust_syntax(*file_id)?)
            }
        }
    }

    /// The syntax node, loading the syntax tree of a stub-backed handle's file.
    pub fn syntax(&self, db: &RoverDb) -> SyntaxNode {
        self.try_syntax(db)
            .unwrap_or_else(|| panic!("{self:?} does not exist in the current file version"))
    }

    pub fn try_syntax_node(&self, db: &RoverDb) -> Option<N>
    where
        N: Clone,
    {
        match &self.0 {
            PsiNodeRepr::Ast(node) => Some(node.clone()),
            PsiNodeRepr::Stub { .. } => N::cast(self.try_syntax(db)?),
        }
    }

    /// The typed AST node, loading the syntax tree of a stub-backed handle's file.
    pub fn syntax_node(&self, db: &RoverDb) -> N
    where
        N: Clone,
    {
        self.try_syntax_node(db)
            .unwrap_or_else(|| panic!("{self:?} does not exist in the current file version"))
    }

    /// An AST-backed handle of the same node.
    pub fn to_ast(&self, db: &RoverDb) -> Option<PsiNode<N>>
    where
        N: Clone,
    {
        self.try_syntax_node(db).map(PsiNode::new)
    }

    pub fn cast<M: AstNode>(&self) -> Option<PsiNode<M>> {
        match &self.0 {
            PsiNodeRepr::Ast(node) => M::cast(node.syntax().clone()).map(PsiNode::new),
            PsiNodeRepr::Stub {
                file_id,
                stub_id,
                ptr,
            } => PsiNode::from_stub(*file_id, *stub_id, *ptr),
        }
    }

    pub fn upcast(&self) -> PsiNode<RsNode> {
        match &self.0 {
            PsiNodeRepr::Ast(node) => PsiNode::new(RsNode(node.syntax().clone())),
            PsiNodeRepr::Stub {
                file_id,
                stub_id,
                ptr,
            } => PsiNode(PsiNodeRepr::Stub {
                file_id: *file_id,
                stub_id: *stub_id,
                ptr: *ptr,
            }),
        }
    }

    /// The stub tree position of a stub-backed handle, `None` for AST-backed handles and for
    /// stubs that no longer exist.
    fn stub_position(&self, db: &RoverDb) -> Option<StubRef> {
        match self.0 {
            PsiNodeRepr::Stub { .. } => self.stub(db),
            PsiNodeRepr::Ast(_) => None,
        }
    }

    /// The first child of type `C`: the first stub child castable to `C` for stub-backed
    /// handles (IntelliJ's `getStubChildOfType`), `ast` applied to the node otherwise.
    pub fn stub_child<C: AstNode>(
        &self,
        db: &RoverDb,
        ast: impl FnOnce(&N) -> Option<C>,
    ) -> Option<PsiNode<C>>
    where
        N: Clone,
    {
        if let Some(stub) = self.stub_position(db) {
            return stub.children().find_map(|child| child.psi::<C>());
        }
        match &self.0 {
            PsiNodeRepr::Ast(node) => ast(node).map(PsiNode::new),
            PsiNodeRepr::Stub { .. } => ast(&self.syntax_node(db)).map(PsiNode::new),
        }
    }

    /// All children of type `C`: the stub children castable to `C` for stub-backed handles
    /// (IntelliJ's `getStubChildrenOfTypeAsList`), `ast` applied to the node otherwise.
    pub fn stub_children<C: AstNode, I: IntoIterator<Item = C>>(
        &self,
        db: &RoverDb,
        ast: impl FnOnce(&N) -> I,
    ) -> Vec<PsiNode<C>>
    where
        N: Clone,
    {
        if let Some(stub) = self.stub_position(db) {
            return stub
                .children()
                .filter_map(|child| child.psi::<C>())
                .collect();
        }
        let children = match &self.0 {
            PsiNodeRepr::Ast(node) => ast(node),
            PsiNodeRepr::Stub { .. } => ast(&self.syntax_node(db)),
        };
        children.into_iter().map(PsiNode::new).collect()
    }

    /// The parent node. Stub-backed handles take the parent stub, which is built from the
    /// parent syntax node, so the syntax tree is not loaded.
    pub fn parent(&self, db: &RoverDb) -> Option<PsiNode<RsNode>> {
        if let Some(stub) = self.stub_position(db) {
            return stub.parent().and_then(|parent| parent.psi());
        }
        self.syntax(db)
            .parent()
            .map(|parent| PsiNode::new(RsNode(parent)))
    }

    /// The context of the node, IntelliJ's `PsiElement.getContext`: the parent, except that
    /// - the context of the root of a code fragment is the element the fragment was created in,
    /// - the context of the root of any other tree with a [`TREE_CONTEXT`], and of the
    ///   top-level elements of that tree, is that context (IntelliJ-Rust's `setContext`, used
    ///   for in-memory macro expansions and synthetic items),
    /// - the context of the root of an in-memory macro expansion without a [`TREE_CONTEXT`],
    ///   and of its top-level elements, is the macro call,
    /// - the context of the top-level elements of a macro expansion or `include!`d file is
    ///   provided by the registered [`ExpansionContextProvider`].
    pub fn context(&self, db: &RoverDb) -> Option<PsiNode<RsNode>> {
        if let Some(stub) = self.stub_position(db) {
            let Some(parent) = stub.parent() else {
                return memory_expansion_context(db, stub.file_id);
            };
            if parent.id == StubTree::ROOT
                && is_expanded_element_kind(stub.raw_kind())
                && let Some(context) = file_expansion_context(db, parent.file_id)
            {
                return Some(context);
            }
            return parent.psi();
        }
        let syntax = self.syntax(db);
        let Some(parent) = syntax.parent() else {
            return tree_context(db, &syntax)
                .or_else(|| memory_expansion_context(db, syntax.origin().file_id()?));
        };
        if let Some(context) = element_context(&syntax) {
            return Some(context);
        }
        if parent.is_root() && is_expanded_element_kind(syntax.kind()) {
            let context = match parent.origin() {
                TreeOrigin::CodeFragment { .. } => None,
                TreeOrigin::Physical(file_id) => parent
                    .tree_root()
                    .user_data()
                    .get(&TREE_CONTEXT)
                    .map(|context| context.psi())
                    .or_else(|| file_expansion_context(db, *file_id)),
                _ => tree_context(db, &parent),
            };
            if context.is_some() {
                return context;
            }
        }
        Some(PsiNode::new(RsNode(parent)))
    }
}

impl<N: AstNode> Relocate for PsiNode<N> {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<PsiNode<N>> {
        self.relocate_node(relocation)
    }
}

impl<N: AstNode> PartialEq for PsiNode<N> {
    fn eq(&self, other: &PsiNode<N>) -> bool {
        self.node_key() == other.node_key()
    }
}

impl<N: AstNode> Eq for PsiNode<N> {}

impl<N: AstNode> Hash for PsiNode<N> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.node_key().hash(state);
    }
}

impl<N: AstNode> fmt::Debug for PsiNode<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let key = self.node_key();
        let kind =
            SyntaxKind::from_raw(key.ptr.raw_kind).map_or("<unknown>", SyntaxKind::debug_name);
        let backing = if self.is_stub_based() { "stub" } else { "ast" };
        write!(
            f,
            "PsiNode({kind}@{:?} {:?} {backing})",
            key.ptr.range, key.tree_id
        )
    }
}

fn rust_kind(raw: RawSyntaxKind) -> SyntaxKind {
    SyntaxKind::from_raw(raw).unwrap_or(SyntaxKind::ERROR)
}

/// A stub of a file's [`StubTree`].
#[derive(Clone)]
pub struct StubRef {
    file_id: FileId,
    tree: Arc<StubTree>,
    id: StubId,
}

impl StubRef {
    pub fn new(file_id: FileId, tree: Arc<StubTree>, id: StubId) -> Option<StubRef> {
        tree.get(id)?;
        Some(StubRef { file_id, tree, id })
    }

    pub fn file_id(&self) -> FileId {
        self.file_id
    }

    pub fn id(&self) -> StubId {
        self.id
    }

    pub fn tree(&self) -> &Arc<StubTree> {
        &self.tree
    }

    pub fn data(&self) -> &StubNodeData {
        self.tree.node(self.id)
    }

    pub fn raw_kind(&self) -> RawSyntaxKind {
        self.data().kind()
    }

    pub fn kind(&self) -> SyntaxKind {
        rust_kind(self.raw_kind())
    }

    pub fn ptr(&self) -> SyntaxNodePtr {
        self.data().ptr
    }

    pub fn node_key(&self) -> NodeKey {
        self.tree.node_key(self.file_id, self.id)
    }

    /// The payload the stub builder attached to the stub, if it has type `P`.
    pub fn payload<P: 'static>(&self) -> Option<&P> {
        self.tree.payload(self.id)
    }

    pub fn parent(&self) -> Option<StubRef> {
        let parent = self.tree.parent(self.id)?;
        Some(self.at(parent))
    }

    pub fn children(&self) -> impl DoubleEndedIterator<Item = StubRef> + '_ {
        self.tree.children(self.id).map(|child| self.at(child))
    }

    /// The stub-backed handle of the stub, if the stub is an `N`.
    pub fn psi<N: AstNode>(&self) -> Option<PsiNode<N>> {
        PsiNode::from_stub(self.file_id, self.id, self.ptr())
    }

    fn at(&self, id: StubId) -> StubRef {
        StubRef {
            file_id: self.file_id,
            tree: self.tree.clone(),
            id,
        }
    }
}

impl fmt::Debug for StubRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StubRef")
            .field("file_id", &self.file_id)
            .field("id", &self.id)
            .field("kind", &self.kind())
            .finish()
    }
}

/// The context of the root of a tree and of its top-level elements (see [`PsiNode::context`]):
/// the element a code fragment was created in, or the element an in-memory macro expansion or a
/// synthetic item is placed into.
pub static TREE_CONTEXT: Key<AnyRsElement> = Key::new("TREE_CONTEXT");

/// The contexts of the elements nested in a tree that are not its top-level elements, such as
/// the elements of an expression, pattern, type or statement expansion that are wrapped into an
/// item to be parsed.
static ELEMENT_CONTEXTS: Key<Mutex<FxHashMap<SyntaxNodePtr, AnyRsElement>>> =
    Key::new("org.rust.lang.core.psi.RS_EXPANSION_CONTEXT");

/// Places the element `node` into `context`: the whole tree if `node` is its top-level element,
/// only the element otherwise.
pub fn set_element_context(node: &SyntaxNode, context: AnyRsElement) {
    if node.parent().is_none_or(|parent| parent.is_root()) {
        set_tree_context(node, context);
        return;
    }
    node.tree_root()
        .user_data()
        .get_or_insert_with(&ELEMENT_CONTEXTS, Mutex::default)
        .lock()
        .insert(SyntaxNodePtr::new(node), context);
}

pub fn element_context(syntax: &SyntaxNode) -> Option<PsiNode<RsNode>> {
    let contexts = syntax.tree_root().user_data().get(&ELEMENT_CONTEXTS)?;
    let context = contexts.lock().get(&SyntaxNodePtr::new(syntax)).cloned();
    context.map(|context| context.psi())
}

/// Places the tree of `root` into `context`, IntelliJ-Rust's `RsExpandedElement.setContext`.
pub fn set_tree_context(root: &SyntaxNode, context: AnyRsElement) {
    root.tree_root().user_data().put(&TREE_CONTEXT, context);
}

/// Provides the contexts the macro expansion engine knows about, IntelliJ's
/// `MacroExpansionManager.getContextOfMacroCallExpandedFrom` and `getIncludedFrom`. Registered
/// as a `dyn ExpansionContextProvider` service.
pub trait ExpansionContextProvider: Send + Sync {
    /// The context of the top-level elements of `file_id`: the context of the macro call the
    /// file is the expansion of, or the module an `include!`d file is included into.
    fn file_context(&self, db: &RoverDb, file_id: FileId) -> Option<AnyRsElement>;
}

/// The context of the file of an in-memory item expansion: the context of the macro call.
fn memory_expansion_context(db: &RoverDb, file_id: FileId) -> Option<PsiNode<RsNode>> {
    MemoryExpansionFiles::find(db, file_id)?
        .context(db)
        .map(|context| context.psi())
}

fn file_expansion_context(db: &RoverDb, file_id: FileId) -> Option<PsiNode<RsNode>> {
    if db.is_dumb_mode() {
        return None;
    }
    let provider = db.try_service::<dyn ExpansionContextProvider>()?;
    provider
        .file_context(db, file_id)
        .map(|context| context.psi())
}

/// The context of the root `root` of a non-physical tree.
fn tree_context(db: &RoverDb, root: &SyntaxNode) -> Option<PsiNode<RsNode>> {
    if let Some(context) = root.tree_root().user_data().get(&TREE_CONTEXT) {
        return Some(context.psi());
    }
    let (tree, ptr) = match root.origin() {
        TreeOrigin::CodeFragment {
            context_tree,
            context_ptr,
            ..
        } => (*context_tree, *context_ptr),
        TreeOrigin::MacroExpansion {
            call_tree,
            call_ptr,
            ..
        } => (*call_tree, *call_ptr),
        TreeOrigin::Physical(_) | TreeOrigin::Doctest { .. } | TreeOrigin::Synthetic { .. } => {
            return None;
        }
    };
    PsiNode::from_file_ptr(db, tree.file_id()?, ptr)
}

/// Kinds of nodes that are files in IntelliJ: Rust files and code fragments.
pub const FILE_KINDS: TokenSet = TokenSet::new(&[
    SyntaxKind::FILE.raw(),
    SyntaxKind::EXPRESSION_CODE_FRAGMENT_ELEMENT.raw(),
    SyntaxKind::STATEMENT_CODE_FRAGMENT_ELEMENT.raw(),
    SyntaxKind::TYPE_REFERENCE_CODE_FRAGMENT_ELEMENT.raw(),
    SyntaxKind::VALUE_PATH_CODE_FRAGMENT_ELEMENT.raw(),
    SyntaxKind::TYPE_PATH_CODE_FRAGMENT_ELEMENT.raw(),
    SyntaxKind::REPL_CODE_FRAGMENT_ELEMENT.raw(),
]);

/// Whether nodes of `kind` are `RsExpandedElement`s: elements that can be produced by a macro
/// expansion.
pub fn is_expanded_element_kind(kind: RawSyntaxKind) -> bool {
    RS_ITEMS.contains(kind)
        || [
            SyntaxKind::MACRO,
            SyntaxKind::MACRO_CALL,
            SyntaxKind::META_ITEM,
        ]
        .iter()
        .any(|it| it.raw() == kind)
        || nodes::RsExpr::can_cast(kind)
        || nodes::RsStmt::can_cast(kind)
        || nodes::RsPat::can_cast(kind)
        || nodes::RsTypeReference::can_cast(kind)
}

/// Types a [`PsiNode<RsNode>`] can be cast to: typed handles, the `AnyRs*` enums and files.
pub trait FromPsiNode: Sized {
    fn from_psi_node(node: PsiNode<RsNode>) -> Option<Self>;
}

impl<N: AstNode> FromPsiNode for PsiNode<N> {
    fn from_psi_node(node: PsiNode<RsNode>) -> Option<PsiNode<N>> {
        node.cast()
    }
}

/// IntelliJ's `PsiElement`: anything that is a handle to a syntax node.
///
/// Navigation follows stubs whenever the handle is stub-backed, so it does not load syntax
/// trees unless it has to look at nodes that have no stubs.
pub trait PsiElement {
    /// The untyped handle of the element.
    fn psi(&self) -> PsiNode<RsNode>;

    fn node_key(&self) -> NodeKey {
        self.psi().node_key()
    }

    fn raw_kind(&self) -> RawSyntaxKind {
        self.node_key().ptr.raw_kind
    }

    fn kind(&self) -> SyntaxKind {
        rust_kind(self.raw_kind())
    }

    fn tree_id(&self) -> TreeId {
        self.node_key().tree_id
    }

    fn text_range(&self) -> TextRange {
        self.node_key().ptr.range
    }

    fn text(&self, db: &RoverDb) -> String {
        self.psi().text(db)
    }

    fn syntax(&self, db: &RoverDb) -> SyntaxNode {
        self.psi().syntax(db)
    }

    fn parent(&self, db: &RoverDb) -> Option<PsiNode<RsNode>> {
        self.psi().parent(db)
    }

    fn context(&self, db: &RoverDb) -> Option<PsiNode<RsNode>> {
        self.psi().context(db)
    }

    /// The element and its ancestors, innermost first, up to the root of its tree.
    fn ancestors<'db>(&self, db: &'db RoverDb) -> impl Iterator<Item = PsiNode<RsNode>> + 'db {
        iter::successors(Some(self.psi()), move |node| node.parent(db))
    }

    fn ancestors_of_type<'db, T: FromPsiNode + 'db>(
        &self,
        db: &'db RoverDb,
    ) -> impl Iterator<Item = T> + 'db {
        self.ancestors(db).filter_map(T::from_psi_node)
    }

    /// The nearest strict ancestor of type `T`, IntelliJ's `getParentOfType(strict = true)`.
    fn ancestor_strict<T: FromPsiNode>(&self, db: &RoverDb) -> Option<T> {
        self.ancestors(db).skip(1).find_map(T::from_psi_node)
    }

    fn ancestor_or_self<T: FromPsiNode>(&self, db: &RoverDb) -> Option<T> {
        self.ancestors(db).find_map(T::from_psi_node)
    }

    /// The element and its contexts, innermost first, up to the first file, IntelliJ's
    /// `contexts`.
    fn contexts<'db>(&self, db: &'db RoverDb) -> impl Iterator<Item = PsiNode<RsNode>> + 'db {
        iter::successors(Some(self.psi()), move |node| {
            if FILE_KINDS.contains(node.raw_kind()) {
                None
            } else {
                node.context(db)
            }
        })
    }

    /// The nearest strict context of type `T`, IntelliJ's `getContextOfType(strict = true)`.
    /// Unlike [`PsiElement::contexts`], it walks through files into the contexts of code
    /// fragments and macro expansions.
    fn context_strict<T: FromPsiNode>(&self, db: &RoverDb) -> Option<T> {
        iter::successors(self.context(db), |node| node.context(db)).find_map(T::from_psi_node)
    }

    fn context_or_self<T: FromPsiNode>(&self, db: &RoverDb) -> Option<T> {
        iter::successors(Some(self.psi()), |node| node.context(db)).find_map(T::from_psi_node)
    }

    /// The first child of type `T`, IntelliJ's `getChildOfType`.
    fn child_of_type<T: FromPsiNode>(&self, db: &RoverDb) -> Option<T> {
        self.syntax(db)
            .children()
            .find_map(|child| T::from_psi_node(PsiNode::new(RsNode(child))))
    }

    /// The children of type `T`, IntelliJ's `getChildrenOfTypeAsList`.
    fn children_of_type<T: FromPsiNode>(&self, db: &RoverDb) -> Vec<T> {
        self.syntax(db)
            .children()
            .filter_map(|child| T::from_psi_node(PsiNode::new(RsNode(child))))
            .collect()
    }

    /// The children of type `T`, taken from the stub tree when the element is stub-backed.
    fn stub_children_of_type<T: FromPsiNode>(&self, db: &RoverDb) -> Vec<T> {
        let psi = self.psi();
        match psi.stub_position(db) {
            Some(stub) => stub
                .children()
                .filter_map(|child| T::from_psi_node(child.psi()?))
                .collect(),
            None => self.children_of_type(db),
        }
    }

    /// The strict descendants of type `T` in preorder, IntelliJ's `findChildrenOfType`.
    fn descendants_of_type<T: FromPsiNode>(&self, db: &RoverDb) -> Vec<T> {
        self.syntax(db)
            .descendants()
            .skip(1)
            .filter_map(|node| T::from_psi_node(PsiNode::new(RsNode(node))))
            .collect()
    }

    /// The first strict descendant of type `T` in preorder, IntelliJ's
    /// `findChildOfType(strict = true)`.
    fn descendant_of_type_strict<T: FromPsiNode>(&self, db: &RoverDb) -> Option<T> {
        self.syntax(db)
            .descendants()
            .skip(1)
            .find_map(|node| T::from_psi_node(PsiNode::new(RsNode(node))))
    }

    fn descendant_of_type_or_self<T: FromPsiNode>(&self, db: &RoverDb) -> Option<T> {
        self.syntax(db)
            .descendants()
            .find_map(|node| T::from_psi_node(PsiNode::new(RsNode(node))))
    }

    /// The descendants of type `T` (the element itself included unless `strict`), taken from
    /// the stub tree when the element has stubs, IntelliJ's `getStubDescendantsOfType`.
    fn stub_descendants_of_type<T: FromPsiNode>(&self, db: &RoverDb, strict: bool) -> Vec<T> {
        let psi = self.psi();
        let Some(stub) = psi.stub(db) else {
            return self
                .syntax(db)
                .descendants()
                .skip(usize::from(strict))
                .filter_map(|node| T::from_psi_node(PsiNode::new(RsNode(node))))
                .collect();
        };
        stub.tree
            .descendants(stub.id)
            .skip(usize::from(strict))
            .filter_map(|id| T::from_psi_node(stub.at(id).psi()?))
            .collect()
    }

    /// Whether this element is `other` or one of its ancestors, IntelliJ's
    /// `PsiTreeUtil.isAncestor(this, other, strict = false)`.
    fn is_ancestor_of(&self, db: &RoverDb, other: &impl PsiElement) -> bool {
        let key = self.node_key();
        if key.tree_id != other.tree_id() || !key.ptr.range.contains_range(other.text_range()) {
            return false;
        }
        other.ancestors(db).any(|node| node.node_key() == key)
    }

    /// The file the element belongs to: a Rust file or a code fragment. `None` for elements of
    /// trees that are not files, such as macro bodies parsed on their own.
    fn containing_file(&self, db: &RoverDb) -> Option<RsFileBase> {
        let psi = self.psi();
        match psi.repr() {
            PsiNodeRepr::Stub { file_id, .. } => RsFileBase::from_file_id(db, *file_id),
            PsiNodeRepr::Ast(node) => RsFileBase::from_root(&node.syntax().root()),
        }
    }
}

impl<N: AstNode> PsiElement for PsiNode<N> {
    fn psi(&self) -> PsiNode<RsNode> {
        self.upcast()
    }

    fn node_key(&self) -> NodeKey {
        PsiNode::node_key(self)
    }
}

/// IntelliJ-Rust's `RsElement`.
pub trait RsElement: PsiElement {
    /// The module the element is declared in, IntelliJ's `containingMod`: the nearest module
    /// among the contexts of the element (in the original file if the element belongs to a
    /// completion copy). The containing module of a file is the file itself, that of a code
    /// fragment is the containing module of its context.
    fn containing_mod(&self, db: &RoverDb) -> Option<AnyRsMod> {
        let psi = self.psi();
        match psi.kind() {
            SyntaxKind::FILE if psi.parent(db).is_none() => {
                let file = AnyRsMod::from_psi_node(psi)?;
                Some(original_or_self(db, &file))
            }
            kind if FILE_KINDS.contains(kind.raw()) => {
                let fragment = RsCodeFragment::from_root(&psi.try_syntax(db)?)?;
                fragment.context().containing_mod(db)
            }
            SyntaxKind::PATH => {
                if let Some(owner) = vis_restriction_mod_owner(db, &psi) {
                    return owner.containing_mod(db);
                }
                let module = self.context_strict::<AnyRsMod>(db)?;
                Some(original_or_self(db, &module))
            }
            _ => {
                let module = self.context_strict::<AnyRsMod>(db)?;
                Some(original_or_self(db, &module))
            }
        }
    }
}

/// For a path inside the visibility restriction of a module item, the module item: the containing
/// module of such a path is the parent module.
/// ```ignore
/// mod foo {
///     pub(in self) mod bar {}
///              //^ containing module is `foo`
/// }
/// ```
fn vis_restriction_mod_owner(db: &RoverDb, path: &PsiNode<RsNode>) -> Option<AnyRsMod> {
    let mut root = path.clone();
    while let Some(parent) = root
        .parent(db)
        .filter(|parent| parent.kind() == SyntaxKind::PATH)
    {
        root = parent;
    }
    let restriction = root.parent(db)?;
    if restriction.kind() != SyntaxKind::VIS_RESTRICTION {
        return None;
    }
    AnyRsMod::from_psi_node(restriction.parent(db)?.parent(db)?)
}

impl<N: AstNode> RsElement for PsiNode<N> {}

macro_rules! any_rs_enum {
    (
        $(#[$meta:meta])*
        $name:ident {
            $($variant:ident($node:ty) = $($kind:ident)|+,)+
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone)]
        pub enum $name {
            $($variant(PsiNode<$node>),)+
        }

        impl $name {
            /// The kinds of the nodes in the set.
            pub const KINDS: TokenSet = TokenSet::new(&[$($(SyntaxKind::$kind.raw(),)+)+]);

            pub fn can_cast(kind: RawSyntaxKind) -> bool {
                $name::KINDS.contains(kind)
            }

            pub fn node_key(&self) -> NodeKey {
                match self {
                    $($name::$variant(node) => node.node_key(),)+
                }
            }

            pub fn is_stub_based(&self) -> bool {
                match self {
                    $($name::$variant(node) => node.is_stub_based(),)+
                }
            }

            /// The handle of the element as a `T`, e.g. a typed `PsiNode`.
            pub fn cast<T: FromPsiNode>(&self) -> Option<T> {
                T::from_psi_node(self.psi())
            }
        }

        impl PsiElement for $name {
            fn psi(&self) -> PsiNode<RsNode> {
                match self {
                    $($name::$variant(node) => node.upcast(),)+
                }
            }

            fn node_key(&self) -> NodeKey {
                $name::node_key(self)
            }
        }

        impl RsElement for $name {}

        impl FromPsiNode for $name {
            fn from_psi_node(node: PsiNode<RsNode>) -> Option<$name> {
                Some(match SyntaxKind::from_raw(node.raw_kind())? {
                    $($(SyntaxKind::$kind)|+ => $name::$variant(node.cast()?),)+
                    _ => return None,
                })
            }
        }

        $(
            impl From<PsiNode<$node>> for $name {
                fn from(node: PsiNode<$node>) -> $name {
                    $name::$variant(node)
                }
            }
        )+

        impl Relocate for $name {
            fn relocate(&self, relocation: &TreeRelocation) -> Option<$name> {
                $name::from_psi_node(self.psi().relocate(relocation)?)
            }
        }

        impl PartialEq for $name {
            fn eq(&self, other: &$name) -> bool {
                self.node_key() == other.node_key()
            }
        }

        impl Eq for $name {}

        impl Hash for $name {
            fn hash<H: Hasher>(&self, state: &mut H) {
                self.node_key().hash(state);
            }
        }
    };
}

macro_rules! into_any_rs_element {
    ($($name:ident),+) => {
        $(
            impl From<$name> for AnyRsElement {
                fn from(element: $name) -> AnyRsElement {
                    AnyRsElement::from_psi_node(element.psi())
                        .expect("invariant: every Rust PSI element is an AnyRsElement")
                }
            }
        )+
    };
}

into_any_rs_element!(
    AnyRsNamedElement,
    AnyRsItemElement,
    AnyRsInferenceContextOwner,
    AnyRsMod
);

any_rs_enum! {
    /// An IntelliJ-Rust `RsMod`: a file or an inline module.
    AnyRsMod {
        File(RsFileNode) = FILE,
        ModItem(nodes::RsModItem) = MOD_ITEM,
    }
}

any_rs_enum! {
    /// An IntelliJ-Rust `RsItemElement`, the element types of `RS_ITEMS`.
    AnyRsItemElement {
        Constant(nodes::RsConstant) = CONSTANT,
        EnumItem(nodes::RsEnumItem) = ENUM_ITEM,
        ExternCrateItem(nodes::RsExternCrateItem) = EXTERN_CRATE_ITEM,
        ForeignModItem(nodes::RsForeignModItem) = FOREIGN_MOD_ITEM,
        Function(nodes::RsFunction) = FUNCTION,
        ImplItem(nodes::RsImplItem) = IMPL_ITEM,
        Macro2(nodes::RsMacro2) = MACRO_2,
        ModDeclItem(nodes::RsModDeclItem) = MOD_DECL_ITEM,
        ModItem(nodes::RsModItem) = MOD_ITEM,
        StructItem(nodes::RsStructItem) = STRUCT_ITEM,
        TraitAlias(nodes::RsTraitAlias) = TRAIT_ALIAS,
        TraitItem(nodes::RsTraitItem) = TRAIT_ITEM,
        TypeAlias(nodes::RsTypeAlias) = TYPE_ALIAS,
        UseItem(nodes::RsUseItem) = USE_ITEM,
    }
}

any_rs_enum! {
    /// An IntelliJ-Rust `RsNamedElement`.
    AnyRsNamedElement {
        File(RsFileNode) = FILE,
        Lifetime(nodes::RsLifetime) = LIFETIME,
        SelfParameter(nodes::RsSelfParameter) = SELF_PARAMETER,
        LifetimeParameter(nodes::RsLifetimeParameter) = LIFETIME_PARAMETER,
        TypeParameter(nodes::RsTypeParameter) = TYPE_PARAMETER,
        ConstParameter(nodes::RsConstParameter) = CONST_PARAMETER,
        Function(nodes::RsFunction) = FUNCTION,
        PatBinding(nodes::RsPatBinding) = PAT_BINDING,
        Constant(nodes::RsConstant) = CONSTANT,
        Alias(nodes::RsAlias) = ALIAS,
        ExternCrateItem(nodes::RsExternCrateItem) = EXTERN_CRATE_ITEM,
        ModItem(nodes::RsModItem) = MOD_ITEM,
        ModDeclItem(nodes::RsModDeclItem) = MOD_DECL_ITEM,
        StructItem(nodes::RsStructItem) = STRUCT_ITEM,
        EnumItem(nodes::RsEnumItem) = ENUM_ITEM,
        EnumVariant(nodes::RsEnumVariant) = ENUM_VARIANT,
        NamedFieldDecl(nodes::RsNamedFieldDecl) = NAMED_FIELD_DECL,
        TraitItem(nodes::RsTraitItem) = TRAIT_ITEM,
        TraitAlias(nodes::RsTraitAlias) = TRAIT_ALIAS,
        TypeAlias(nodes::RsTypeAlias) = TYPE_ALIAS,
        LabelDecl(nodes::RsLabelDecl) = LABEL_DECL,
        Macro(nodes::RsMacro) = MACRO,
        MacroBinding(nodes::RsMacroBinding) = MACRO_BINDING,
        Macro2(nodes::RsMacro2) = MACRO_2,
        TypeReferenceCodeFragmentElement(nodes::RsTypeReferenceCodeFragmentElement) = TYPE_REFERENCE_CODE_FRAGMENT_ELEMENT,
    }
}

any_rs_enum! {
    /// An IntelliJ-Rust `RsInferenceContextOwner`: an element whose contents are type-checked
    /// as a whole.
    AnyRsInferenceContextOwner {
        Function(nodes::RsFunction) = FUNCTION,
        Constant(nodes::RsConstant) = CONSTANT,
        ConstParameter(nodes::RsConstParameter) = CONST_PARAMETER,
        DefaultParameterValue(nodes::RsDefaultParameterValue) = DEFAULT_PARAMETER_VALUE,
        VariantDiscriminant(nodes::RsVariantDiscriminant) = VARIANT_DISCRIMINANT,
        ArrayType(nodes::RsArrayType) = ARRAY_TYPE,
        Path(nodes::RsPath) = PATH,
        ExpressionCodeFragmentElement(nodes::RsExpressionCodeFragmentElement) = EXPRESSION_CODE_FRAGMENT_ELEMENT,
        ValuePathCodeFragmentElement(nodes::RsValuePathCodeFragmentElement) = VALUE_PATH_CODE_FRAGMENT_ELEMENT,
        TypePathCodeFragmentElement(nodes::RsTypePathCodeFragmentElement) = TYPE_PATH_CODE_FRAGMENT_ELEMENT,
        ReplCodeFragmentElement(nodes::RsReplCodeFragmentElement) = REPL_CODE_FRAGMENT_ELEMENT,
    }
}

any_rs_enum! {
    /// Any IntelliJ-Rust `RsElement`.
    AnyRsElement {
        File(RsFileNode) = FILE,
        ExpressionCodeFragmentElement(nodes::RsExpressionCodeFragmentElement) = EXPRESSION_CODE_FRAGMENT_ELEMENT,
        StatementCodeFragmentElement(nodes::RsStatementCodeFragmentElement) = STATEMENT_CODE_FRAGMENT_ELEMENT,
        TypeReferenceCodeFragmentElement(nodes::RsTypeReferenceCodeFragmentElement) = TYPE_REFERENCE_CODE_FRAGMENT_ELEMENT,
        ValuePathCodeFragmentElement(nodes::RsValuePathCodeFragmentElement) = VALUE_PATH_CODE_FRAGMENT_ELEMENT,
        TypePathCodeFragmentElement(nodes::RsTypePathCodeFragmentElement) = TYPE_PATH_CODE_FRAGMENT_ELEMENT,
        ReplCodeFragmentElement(nodes::RsReplCodeFragmentElement) = REPL_CODE_FRAGMENT_ELEMENT,
        InnerAttr(nodes::RsInnerAttr) = INNER_ATTR,
        OuterAttr(nodes::RsOuterAttr) = OUTER_ATTR,
        MetaItem(nodes::RsMetaItem) = META_ITEM,
        MetaItemArgs(nodes::RsMetaItemArgs) = META_ITEM_ARGS,
        Path(nodes::RsPath) = PATH,
        TypeQual(nodes::RsTypeQual) = TYPE_QUAL,
        TypeArgumentList(nodes::RsTypeArgumentList) = TYPE_ARGUMENT_LIST,
        AssocTypeBinding(nodes::RsAssocTypeBinding) = ASSOC_TYPE_BINDING,
        TraitRef(nodes::RsTraitRef) = TRAIT_REF,
        Vis(nodes::RsVis) = VIS,
        VisRestriction(nodes::RsVisRestriction) = VIS_RESTRICTION,
        Lifetime(nodes::RsLifetime) = LIFETIME,
        ValueParameter(nodes::RsValueParameter) = VALUE_PARAMETER,
        DefaultParameterValue(nodes::RsDefaultParameterValue) = DEFAULT_PARAMETER_VALUE,
        SelfParameter(nodes::RsSelfParameter) = SELF_PARAMETER,
        ValueParameterList(nodes::RsValueParameterList) = VALUE_PARAMETER_LIST,
        Variadic(nodes::RsVariadic) = VARIADIC,
        TypeParameterList(nodes::RsTypeParameterList) = TYPE_PARAMETER_LIST,
        LifetimeParameter(nodes::RsLifetimeParameter) = LIFETIME_PARAMETER,
        LifetimeParamBounds(nodes::RsLifetimeParamBounds) = LIFETIME_PARAM_BOUNDS,
        TypeParameter(nodes::RsTypeParameter) = TYPE_PARAMETER,
        ConstParameter(nodes::RsConstParameter) = CONST_PARAMETER,
        TypeParamBounds(nodes::RsTypeParamBounds) = TYPE_PARAM_BOUNDS,
        Polybound(nodes::RsPolybound) = POLYBOUND,
        PreciseCapturing(nodes::RsPreciseCapturing) = PRECISE_CAPTURING,
        WhereClause(nodes::RsWhereClause) = WHERE_CLAUSE,
        SuperStructs(nodes::RsSuperStructs) = SUPER_STRUCTS,
        WherePred(nodes::RsWherePred) = WHERE_PRED,
        ForLifetimes(nodes::RsForLifetimes) = FOR_LIFETIMES,
        TildeConst(nodes::RsTildeConst) = TILDE_CONST,
        ExternAbi(nodes::RsExternAbi) = EXTERN_ABI,
        RetType(nodes::RsRetType) = RET_TYPE,
        Function(nodes::RsFunction) = FUNCTION,
        OrPat(nodes::RsOrPat) = OR_PAT,
        PatBox(nodes::RsPatBox) = PAT_BOX,
        PatIdent(nodes::RsPatIdent) = PAT_IDENT,
        PatStruct(nodes::RsPatStruct) = PAT_STRUCT,
        PatTupleStruct(nodes::RsPatTupleStruct) = PAT_TUPLE_STRUCT,
        PatConst(nodes::RsPatConst) = PAT_CONST,
        PatRange(nodes::RsPatRange) = PAT_RANGE,
        PatTup(nodes::RsPatTup) = PAT_TUP,
        PatSlice(nodes::RsPatSlice) = PAT_SLICE,
        PatRef(nodes::RsPatRef) = PAT_REF,
        PatWild(nodes::RsPatWild) = PAT_WILD,
        PatRest(nodes::RsPatRest) = PAT_REST,
        PatBinding(nodes::RsPatBinding) = PAT_BINDING,
        PatFieldFull(nodes::RsPatFieldFull) = PAT_FIELD_FULL,
        PatField(nodes::RsPatField) = PAT_FIELD,
        BindingMode(nodes::RsBindingMode) = BINDING_MODE,
        Constant(nodes::RsConstant) = CONSTANT,
        UseItem(nodes::RsUseItem) = USE_ITEM,
        UseSpeck(nodes::RsUseSpeck) = USE_SPECK,
        UseGroup(nodes::RsUseGroup) = USE_GROUP,
        Alias(nodes::RsAlias) = ALIAS,
        ExternCrateItem(nodes::RsExternCrateItem) = EXTERN_CRATE_ITEM,
        ModItem(nodes::RsModItem) = MOD_ITEM,
        ModDeclItem(nodes::RsModDeclItem) = MOD_DECL_ITEM,
        ForeignModItem(nodes::RsForeignModItem) = FOREIGN_MOD_ITEM,
        StructItem(nodes::RsStructItem) = STRUCT_ITEM,
        EnumItem(nodes::RsEnumItem) = ENUM_ITEM,
        EnumBody(nodes::RsEnumBody) = ENUM_BODY,
        EnumVariant(nodes::RsEnumVariant) = ENUM_VARIANT,
        BlockFields(nodes::RsBlockFields) = BLOCK_FIELDS,
        TupleFields(nodes::RsTupleFields) = TUPLE_FIELDS,
        VariantDiscriminant(nodes::RsVariantDiscriminant) = VARIANT_DISCRIMINANT,
        NamedFieldDecl(nodes::RsNamedFieldDecl) = NAMED_FIELD_DECL,
        TupleFieldDecl(nodes::RsTupleFieldDecl) = TUPLE_FIELD_DECL,
        TraitItem(nodes::RsTraitItem) = TRAIT_ITEM,
        ImplItem(nodes::RsImplItem) = IMPL_ITEM,
        Members(nodes::RsMembers) = MEMBERS,
        TraitAliasBounds(nodes::RsTraitAliasBounds) = TRAIT_ALIAS_BOUNDS,
        TraitAlias(nodes::RsTraitAlias) = TRAIT_ALIAS,
        ArrayType(nodes::RsArrayType) = ARRAY_TYPE,
        RefLikeType(nodes::RsRefLikeType) = REF_LIKE_TYPE,
        FnPointerType(nodes::RsFnPointerType) = FN_POINTER_TYPE,
        MacroType(nodes::RsMacroType) = MACRO_TYPE,
        TupleType(nodes::RsTupleType) = TUPLE_TYPE,
        ParenType(nodes::RsParenType) = PAREN_TYPE,
        Bound(nodes::RsBound) = BOUND,
        ForInType(nodes::RsForInType) = FOR_IN_TYPE,
        PathType(nodes::RsPathType) = PATH_TYPE,
        UnitType(nodes::RsUnitType) = UNIT_TYPE,
        NeverType(nodes::RsNeverType) = NEVER_TYPE,
        InferType(nodes::RsInferType) = INFER_TYPE,
        TraitType(nodes::RsTraitType) = TRAIT_TYPE,
        TypeAlias(nodes::RsTypeAlias) = TYPE_ALIAS,
        BlockExpr(nodes::RsBlockExpr) = BLOCK_EXPR,
        BinaryExpr(nodes::RsBinaryExpr) = BINARY_EXPR,
        BinaryOp(nodes::RsBinaryOp) = BINARY_OP,
        CastExpr(nodes::RsCastExpr) = CAST_EXPR,
        TryExpr(nodes::RsTryExpr) = TRY_EXPR,
        UnaryExpr(nodes::RsUnaryExpr) = UNARY_EXPR,
        PrefixIncExpr(nodes::RsPrefixIncExpr) = PREFIX_INC_EXPR,
        PostfixIncExpr(nodes::RsPostfixIncExpr) = POSTFIX_INC_EXPR,
        PostfixDecExpr(nodes::RsPostfixDecExpr) = POSTFIX_DEC_EXPR,
        Inc(nodes::RsInc) = INC,
        Dec(nodes::RsDec) = DEC,
        LambdaExpr(nodes::RsLambdaExpr) = LAMBDA_EXPR,
        StructLiteral(nodes::RsStructLiteral) = STRUCT_LITERAL,
        StructLiteralBody(nodes::RsStructLiteralBody) = STRUCT_LITERAL_BODY,
        StructLiteralField(nodes::RsStructLiteralField) = STRUCT_LITERAL_FIELD,
        PathExpr(nodes::RsPathExpr) = PATH_EXPR,
        WhileExpr(nodes::RsWhileExpr) = WHILE_EXPR,
        Condition(nodes::RsCondition) = CONDITION,
        LoopExpr(nodes::RsLoopExpr) = LOOP_EXPR,
        ContExpr(nodes::RsContExpr) = CONT_EXPR,
        BreakExpr(nodes::RsBreakExpr) = BREAK_EXPR,
        ForExpr(nodes::RsForExpr) = FOR_EXPR,
        LabelDecl(nodes::RsLabelDecl) = LABEL_DECL,
        Label(nodes::RsLabel) = LABEL,
        MatchExpr(nodes::RsMatchExpr) = MATCH_EXPR,
        MatchBody(nodes::RsMatchBody) = MATCH_BODY,
        MatchArm(nodes::RsMatchArm) = MATCH_ARM,
        MatchArmGuard(nodes::RsMatchArmGuard) = MATCH_ARM_GUARD,
        IfExpr(nodes::RsIfExpr) = IF_EXPR,
        ElseBranch(nodes::RsElseBranch) = ELSE_BRANCH,
        LetExpr(nodes::RsLetExpr) = LET_EXPR,
        RetExpr(nodes::RsRetExpr) = RET_EXPR,
        UnitExpr(nodes::RsUnitExpr) = UNIT_EXPR,
        UnderscoreExpr(nodes::RsUnderscoreExpr) = UNDERSCORE_EXPR,
        TupleExpr(nodes::RsTupleExpr) = TUPLE_EXPR,
        ParenExpr(nodes::RsParenExpr) = PAREN_EXPR,
        ArrayExpr(nodes::RsArrayExpr) = ARRAY_EXPR,
        RangeExpr(nodes::RsRangeExpr) = RANGE_EXPR,
        IndexExpr(nodes::RsIndexExpr) = INDEX_EXPR,
        CallExpr(nodes::RsCallExpr) = CALL_EXPR,
        ValueArgumentList(nodes::RsValueArgumentList) = VALUE_ARGUMENT_LIST,
        DotExpr(nodes::RsDotExpr) = DOT_EXPR,
        FieldLookup(nodes::RsFieldLookup) = FIELD_LOOKUP,
        MethodCall(nodes::RsMethodCall) = METHOD_CALL,
        LitExpr(nodes::RsLitExpr) = LIT_EXPR,
        YieldExpr(nodes::RsYieldExpr) = YIELD_EXPR,
        Macro(nodes::RsMacro) = MACRO,
        MacroBody(nodes::RsMacroBody) = MACRO_BODY,
        MacroCase(nodes::RsMacroCase) = MACRO_CASE,
        MacroPattern(nodes::RsMacroPattern) = MACRO_PATTERN,
        MacroPatternContents(nodes::RsMacroPatternContents) = MACRO_PATTERN_CONTENTS,
        MacroBinding(nodes::RsMacroBinding) = MACRO_BINDING,
        MetaVarIdentifier(nodes::RsMetaVarIdentifier) = META_VAR_IDENTIFIER,
        MacroBindingGroup(nodes::RsMacroBindingGroup) = MACRO_BINDING_GROUP,
        MacroBindingGroupSeparator(nodes::RsMacroBindingGroupSeparator) = MACRO_BINDING_GROUP_SEPARATOR,
        MacroExpansion(nodes::RsMacroExpansion) = MACRO_EXPANSION,
        MacroExpansionContents(nodes::RsMacroExpansionContents) = MACRO_EXPANSION_CONTENTS,
        MacroReference(nodes::RsMacroReference) = MACRO_REFERENCE,
        MacroExpansionReferenceGroup(nodes::RsMacroExpansionReferenceGroup) = MACRO_EXPANSION_REFERENCE_GROUP,
        MacroExpansionGroupSeparator(nodes::RsMacroExpansionGroupSeparator) = MACRO_EXPANSION_GROUP_SEPARATOR,
        Macro2(nodes::RsMacro2) = MACRO_2,
        MacroCall(nodes::RsMacroCall) = MACRO_CALL,
        MacroArgument(nodes::RsMacroArgument) = MACRO_ARGUMENT,
        MacroArgumentTT(nodes::RsMacroArgumentTT) = MACRO_ARGUMENT_TT,
        MacroBodyIdent(nodes::RsMacroBodyIdent) = MACRO_BODY_IDENT,
        MacroBodyQuoteIdent(nodes::RsMacroBodyQuoteIdent) = MACRO_BODY_QUOTE_IDENT,
        CompactTT(nodes::RsCompactTT) = COMPACT_TT,
        TT(nodes::RsTT) = TT,
        ExprMacroArgument(nodes::RsExprMacroArgument) = EXPR_MACRO_ARGUMENT,
        FormatMacroArgument(nodes::RsFormatMacroArgument) = FORMAT_MACRO_ARGUMENT,
        FormatMacroArg(nodes::RsFormatMacroArg) = FORMAT_MACRO_ARG,
        AssertMacroArgument(nodes::RsAssertMacroArgument) = ASSERT_MACRO_ARGUMENT,
        VecMacroArgument(nodes::RsVecMacroArgument) = VEC_MACRO_ARGUMENT,
        AsmMacroArgument(nodes::RsAsmMacroArgument) = ASM_MACRO_ARGUMENT,
        AsmMacroArg(nodes::RsAsmMacroArg) = ASM_MACRO_ARG,
        AsmMacroOperand(nodes::RsAsmMacroOperand) = ASM_MACRO_OPERAND,
        AsmMacroRegOperand(nodes::RsAsmMacroRegOperand) = ASM_MACRO_REG_OPERAND,
        AsmMacroRegDir(nodes::RsAsmMacroRegDir) = ASM_MACRO_REG_DIR,
        AsmMacroRegSpec(nodes::RsAsmMacroRegSpec) = ASM_MACRO_REG_SPEC,
        AsmMacroRegTarget(nodes::RsAsmMacroRegTarget) = ASM_MACRO_REG_TARGET,
        AsmMacroOptions(nodes::RsAsmMacroOptions) = ASM_MACRO_OPTIONS,
        AsmMacroOption(nodes::RsAsmMacroOption) = ASM_MACRO_OPTION,
        IncludeMacroArgument(nodes::RsIncludeMacroArgument) = INCLUDE_MACRO_ARGUMENT,
        ConcatMacroArgument(nodes::RsConcatMacroArgument) = CONCAT_MACRO_ARGUMENT,
        EnvMacroArgument(nodes::RsEnvMacroArgument) = ENV_MACRO_ARGUMENT,
        MacroExpr(nodes::RsMacroExpr) = MACRO_EXPR,
        PatMacro(nodes::RsPatMacro) = PAT_MACRO,
        Block(nodes::RsBlock) = BLOCK,
        ExprStmt(nodes::RsExprStmt) = EXPR_STMT,
        LetDecl(nodes::RsLetDecl) = LET_DECL,
        LetElseBranch(nodes::RsLetElseBranch) = LET_ELSE_BRANCH,
        EmptyStmt(nodes::RsEmptyStmt) = EMPTY_STMT,
        DocComment(doc::RsDocComment) = INNER_BLOCK_DOC_COMMENT
            | OUTER_BLOCK_DOC_COMMENT
            | INNER_EOL_DOC_COMMENT
            | OUTER_EOL_DOC_COMMENT,
        DocAtxHeading(doc::RsDocAtxHeading) = DOC_ATX_HEADING,
        DocSetextHeading(doc::RsDocSetextHeading) = DOC_SETEXT_HEADING,
        DocEmphasis(doc::RsDocEmphasis) = DOC_EMPHASIS,
        DocStrong(doc::RsDocStrong) = DOC_STRONG,
        DocCodeSpan(doc::RsDocCodeSpan) = DOC_CODE_SPAN,
        DocAutoLink(doc::RsDocAutoLink) = DOC_AUTO_LINK,
        DocInlineLink(doc::RsDocInlineLink) = DOC_INLINE_LINK,
        DocLinkReferenceShort(doc::RsDocLinkReferenceShort) = DOC_SHORT_REFERENCE_LINK,
        DocLinkReferenceFull(doc::RsDocLinkReferenceFull) = DOC_FULL_REFERENCE_LINK,
        DocLinkDefinition(doc::RsDocLinkDefinition) = DOC_LINK_DEFINITION,
        DocLinkText(doc::RsDocLinkText) = DOC_LINK_TEXT,
        DocLinkLabel(doc::RsDocLinkLabel) = DOC_LINK_LABEL,
        DocLinkTitle(doc::RsDocLinkTitle) = DOC_LINK_TITLE,
        DocLinkDestination(doc::RsDocLinkDestination) = DOC_LINK_DESTINATION,
        DocCodeFence(doc::RsDocCodeFence) = DOC_CODE_FENCE,
        DocCodeBlock(doc::RsDocCodeBlock) = DOC_CODE_BLOCK,
        DocHtmlBlock(doc::RsDocHtmlBlock) = DOC_HTML_BLOCK,
        DocCodeFenceStartEnd(doc::RsDocCodeFenceStartEnd) = DOC_CODE_FENCE_START_END,
        DocCodeFenceLang(doc::RsDocCodeFenceLang) = DOC_CODE_FENCE_LANG,
    }
}

#[cfg(test)]
pub(crate) mod test_utils {
    use rover_base::vfs::VfsPath;
    use rover_db::Change;
    use rover_db::stubs::StubTreeBuilder;
    use rover_syntax::generated::STUBBED_KINDS;
    use rover_syntax::red::WalkEvent;

    use super::*;

    /// Stubs every node of a stubbed kind.
    pub(crate) fn build_stubs(_file_id: FileId, root: &SyntaxNode) -> Option<StubTree> {
        let mut builder = StubTreeBuilder::new(SyntaxNodePtr::new(root), ());
        for event in root.preorder().skip(1) {
            match event {
                WalkEvent::Enter(node) if STUBBED_KINDS.contains(node.kind()) => {
                    builder.start_node(SyntaxNodePtr::new(&node), ());
                }
                WalkEvent::Leave(node) if node != *root && STUBBED_KINDS.contains(node.kind()) => {
                    builder.finish_node();
                }
                _ => {}
            }
        }
        Some(builder.finish())
    }

    pub(crate) fn db_with_stubs() -> RoverDb {
        let db = RoverDb::new();
        db.set_stub_builder(build_stubs);
        db
    }

    pub(crate) fn add_file(db: &RoverDb, path: &str, text: &str) -> FileId {
        let path = VfsPath::new_memory(path);
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        db.vfs().file_id(&path).unwrap()
    }

    /// The stub-backed handle of the first stub of type `N` of `file_id` in preorder.
    pub(crate) fn first_stub<N: AstNode>(db: &RoverDb, file_id: FileId) -> PsiNode<N> {
        let tree = db.file_stub(file_id).unwrap();
        tree.descendants(StubTree::ROOT)
            .find_map(|id| PsiNode::from_stub_tree(file_id, &tree, id))
            .unwrap()
    }

    /// The AST-backed handle of the first node of type `N` of `file_id` in preorder.
    pub(crate) fn first_ast<N: AstNode>(db: &RoverDb, file_id: FileId) -> PsiNode<N> {
        db.rust_syntax(file_id)
            .unwrap()
            .descendants()
            .find_map(N::cast)
            .map(PsiNode::new)
            .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::hash_map::DefaultHasher;

    use rover_syntax::generated::nodes::{
        RsBlockFields, RsFunction, RsImplItem, RsNamedFieldDecl, RsStructItem,
    };
    use rover_syntax::parser::parse_expression_code_fragment;

    use super::test_utils::*;
    use super::*;
    use crate::psi::rs_code_fragment::RsCodeFragment;
    use crate::psi::rs_file::RsFile;
    use crate::psi::rs_psi_factory::RsPsiFactory;

    fn hash_of(value: &impl Hash) -> u64 {
        let mut hasher = DefaultHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    }

    const TEXT: &str = "struct S { a: i32, b: u8 }\nimpl S {\n    fn foo(&self) -> i32 { 1 }\n}\n";

    #[test]
    fn stub_and_ast_handles_are_equal() {
        let db = db_with_stubs();
        let file = add_file(&db, "/main.rs", TEXT);
        let stub = first_stub::<RsFunction>(&db, file);
        let ast = first_ast::<RsFunction>(&db, file);
        assert!(stub.is_stub_based());
        assert!(!ast.is_stub_based());
        assert_eq!(stub, ast);
        assert_eq!(hash_of(&stub), hash_of(&ast));
        assert_eq!(stub.node_key(), ast.node_key());

        let any_stub = AnyRsElement::from(stub.clone());
        let any_ast = AnyRsElement::from(ast.clone());
        assert_eq!(any_stub, any_ast);
        assert_eq!(hash_of(&any_stub), hash_of(&any_ast));
        let item = AnyRsItemElement::from(stub.clone());
        assert_eq!(item, AnyRsItemElement::from(ast.clone()));
        assert_eq!(hash_of(&item), hash_of(&AnyRsItemElement::from(ast)));
        assert_eq!(AnyRsElement::from(item), any_stub);

        let other = first_stub::<RsStructItem>(&db, file);
        assert_ne!(other.upcast(), stub.upcast());
    }

    #[test]
    fn stub_navigation_does_not_load_ast() {
        let db = db_with_stubs();
        let file = add_file(&db, "/main.rs", TEXT);
        db.check_ast_not_loaded(move |it| it == file);
        let function = first_stub::<RsFunction>(&db, file);
        assert_eq!(function.text(&db), "fn foo(&self) -> i32 { 1 }");
        assert_eq!(function.kind(), SyntaxKind::FUNCTION);
        let impl_ = function
            .ancestor_strict::<PsiNode<RsImplItem>>(&db)
            .unwrap();
        assert!(impl_.is_stub_based());
        assert!(impl_.text(&db).starts_with("impl S"));
        let module = function.containing_mod(&db).unwrap();
        assert!(matches!(module, AnyRsMod::File(_)));
        assert!(module.is_stub_based());
        assert!(function.context_strict::<AnyRsItemElement>(&db).is_some());
        let named = first_stub::<RsStructItem>(&db, file)
            .stub_descendants_of_type::<PsiNode<RsNamedFieldDecl>>(&db, true);
        assert_eq!(named.len(), 2);
        assert!(function.stub(&db).is_some());
        assert!(matches!(
            function.containing_file(&db),
            Some(RsFileBase::File(_))
        ));
        assert!(!db.is_ast_loaded(file));
    }

    #[test]
    fn generated_accessors_read_stubs() {
        let db = db_with_stubs();
        let file = add_file(
            &db,
            "/main.rs",
            "struct S<'a, T> { a: &'a T, b: u8 }\n\
             impl S { fn foo(&self, x: i32) -> Vec<u8> { x + 1 } }\n\
             use a::{b, c as d};\n\
             const C: u8 = 1 + 2;\n",
        );
        db.check_ast_not_loaded(move |it| it == file);

        let structure = first_stub::<RsStructItem>(&db, file);
        let fields = structure.block_fields(&db).unwrap();
        let named = fields.named_field_decl_list(&db);
        assert_eq!(named.len(), 2);
        assert!(named.iter().all(PsiNode::is_stub_based));
        assert_eq!(named[1].text(&db), "b: u8");
        let parameters = structure.type_parameter_list(&db).unwrap();
        assert_eq!(parameters.lifetime_parameter_list(&db).len(), 1);
        assert_eq!(parameters.type_parameter_list(&db).len(), 1);
        assert!(structure.tuple_fields(&db).is_none());

        let function = first_stub::<RsFunction>(&db, file);
        let parameters = function.value_parameter_list(&db).unwrap();
        assert!(parameters.self_parameter(&db).is_some());
        assert_eq!(parameters.value_parameter_list(&db).len(), 1);
        assert_eq!(function.ret_type(&db).unwrap().text(&db), "-> Vec<u8>");
        assert!(function.where_clause(&db).is_none());

        let use_item = first_stub::<nodes::RsUseItem>(&db, file);
        let group = use_item.use_speck(&db).unwrap().use_group(&db).unwrap();
        let specks = group.use_speck_list(&db);
        assert_eq!(specks.len(), 2);
        assert_eq!(specks[1].alias(&db).unwrap().text(&db), "as d");

        let constant = first_stub::<nodes::RsConstant>(&db, file);
        let binary = constant
            .expr(&db)
            .unwrap()
            .cast::<nodes::RsBinaryExpr>()
            .unwrap();
        assert!(binary.is_stub_based());
        assert_eq!(binary.left(&db).unwrap().text(&db), "1");
        assert_eq!(binary.right(&db).unwrap().text(&db), "2");
        assert_eq!(binary.expr_list(&db).len(), 2);
        assert!(!db.is_ast_loaded(file));

        db.clear_ast_load_filter();
        let ast_fields = first_ast::<RsStructItem>(&db, file)
            .block_fields(&db)
            .unwrap();
        assert!(!ast_fields.is_stub_based());
        assert_eq!(ast_fields, fields);
        assert_eq!(ast_fields.named_field_decl_list(&db), named);
        let binary = first_ast::<nodes::RsBinaryExpr>(&db, file);
        assert_eq!(binary.left(&db).unwrap().text(&db), "x");
        assert_eq!(binary.right(&db).unwrap().text(&db), "1");
    }

    #[test]
    #[should_panic]
    fn syntax_of_stub_loads_ast() {
        let db = db_with_stubs();
        let file = add_file(&db, "/main.rs", TEXT);
        db.check_ast_not_loaded(move |it| it == file);
        first_stub::<RsFunction>(&db, file).syntax(&db);
    }

    #[test]
    fn upgrade_to_ast() {
        let db = db_with_stubs();
        let file = add_file(&db, "/main.rs", TEXT);
        let stub = first_stub::<RsBlockFields>(&db, file);
        let ast = stub.to_ast(&db).unwrap();
        assert!(!ast.is_stub_based());
        assert_eq!(ast, stub);
        assert_eq!(ast.syntax_node(&db).named_field_decl_list().count(), 2);
        assert!(db.is_ast_loaded(file));
        assert_eq!(ast.parent(&db).unwrap().kind(), SyntaxKind::STRUCT_ITEM);
        assert_eq!(
            ast.ancestors(&db).map(|it| it.kind()).collect::<Vec<_>>(),
            [
                SyntaxKind::BLOCK_FIELDS,
                SyntaxKind::STRUCT_ITEM,
                SyntaxKind::FILE
            ]
        );
        let file_node = ast.ancestor_strict::<PsiNode<RsFileNode>>(&db).unwrap();
        assert!(file_node.is_ancestor_of(&db, &ast));
        assert!(!ast.is_ancestor_of(&db, &file_node));
        assert_eq!(file_node.children_of_type::<AnyRsItemElement>(&db).len(), 2);
        assert_eq!(
            file_node
                .descendants_of_type::<PsiNode<RsNamedFieldDecl>>(&db)
                .len(),
            2
        );
    }

    #[test]
    fn contexts_of_synthetic_trees() {
        let db = db_with_stubs();
        let file = add_file(&db, "/main.rs", TEXT);
        let impl_ = first_stub::<RsImplItem>(&db, file);
        let module = RsPsiFactory::new().create_mod_item("__tmp__", "use super::*;");
        set_tree_context(&module.syntax().root(), impl_.clone().into());
        let module = PsiNode::new(module);
        assert_eq!(module.context(&db), Some(impl_.upcast()));
        assert_eq!(
            module.containing_mod(&db),
            Some(AnyRsMod::from(RsFile::from_file_id(&db, file).unwrap()))
        );
        let use_item = module
            .descendant_of_type_strict::<PsiNode<nodes::RsUseItem>>(&db)
            .unwrap();
        assert_eq!(
            use_item.containing_mod(&db),
            Some(AnyRsMod::from(module.clone()))
        );
        let root = module.parent(&db).unwrap();
        assert_eq!(root.kind(), SyntaxKind::FILE);
        assert_eq!(root.context(&db), Some(impl_.upcast()));
    }

    #[test]
    fn contexts_of_code_fragments() {
        let db = db_with_stubs();
        let file = add_file(&db, "/main.rs", TEXT);
        let function = first_stub::<RsFunction>(&db, file);
        let fragment = RsCodeFragment::new_expression("1 + 2", function.clone().into(), None);
        let expr = fragment.expr().unwrap();
        assert_eq!(
            expr.context_strict::<PsiNode<RsFunction>>(&db),
            Some(function.clone())
        );
        assert_eq!(
            expr.contexts(&db).last().map(|it| it.kind()),
            Some(SyntaxKind::EXPRESSION_CODE_FRAGMENT_ELEMENT)
        );
        assert!(expr.ancestor_strict::<PsiNode<RsFunction>>(&db).is_none());
        assert!(matches!(expr.containing_mod(&db), Some(AnyRsMod::File(_))));

        let parse = parse_expression_code_fragment(
            "x",
            TreeOrigin::CodeFragment {
                tree_id: TreeId::next_ephemeral(),
                context_tree: TreeId::from_file(file),
                context_ptr: function.ptr(),
                kind: rover_syntax::red::CodeFragmentKind::Expression,
            },
        );
        let root = PsiNode::new(RsNode::from(parse.syntax_node()));
        assert_eq!(root.context(&db), Some(function.upcast()));
    }
}
