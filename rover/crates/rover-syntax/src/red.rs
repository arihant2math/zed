use std::fmt;
use std::hash::{Hash, Hasher};
use std::iter;

use parking_lot::Mutex;
use rover_base::ids::{FileId, TreeId};
use rover_base::text::{TextRange, TextSize};
use rover_base::user_data::UserDataMap;
use rustc_hash::FxHashMap;
use triomphe::Arc;

use crate::doc_syntax::RsDocCommentElementType;
use crate::green::{GreenElement, GreenNode, GreenToken, RawSyntaxKind};
use crate::ptr::{NodeKey, SyntaxNodePtr};

/// The kind of code fragment a [`TreeOrigin::CodeFragment`] tree was parsed as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CodeFragmentKind {
    Expression,
    Statement,
    TypeReference,
    ValuePath,
    TypePath,
    Repl,
}

/// Where a syntax tree comes from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TreeOrigin {
    Physical(FileId),
    MacroExpansion {
        tree_id: TreeId,
        file_id: Option<FileId>,
        call_tree: TreeId,
        call_ptr: SyntaxNodePtr,
    },
    /// A fragment parsed in the context of the element `context_ptr` of tree `context_tree`.
    CodeFragment {
        tree_id: TreeId,
        context_tree: TreeId,
        context_ptr: SyntaxNodePtr,
        kind: CodeFragmentKind,
    },
    Doctest {
        tree_id: TreeId,
        host_file: FileId,
        host_range: TextRange,
    },
    Synthetic {
        tree_id: TreeId,
    },
}

impl TreeOrigin {
    pub fn synthetic() -> TreeOrigin {
        TreeOrigin::Synthetic {
            tree_id: TreeId::next_ephemeral(),
        }
    }

    pub fn tree_id(&self) -> TreeId {
        match *self {
            TreeOrigin::Physical(file_id) => TreeId::from_file(file_id),
            TreeOrigin::MacroExpansion { tree_id, .. }
            | TreeOrigin::CodeFragment { tree_id, .. }
            | TreeOrigin::Doctest { tree_id, .. }
            | TreeOrigin::Synthetic { tree_id } => tree_id,
        }
    }

    /// The file whose contents the tree represents, if any.
    pub fn file_id(&self) -> Option<FileId> {
        match *self {
            TreeOrigin::Physical(file_id) => Some(file_id),
            TreeOrigin::MacroExpansion { file_id, .. } => file_id,
            TreeOrigin::CodeFragment { .. }
            | TreeOrigin::Doctest { .. }
            | TreeOrigin::Synthetic { .. } => None,
        }
    }
}

/// Per-tree state shared by all red nodes of one syntax tree.
pub struct TreeRoot {
    origin: TreeOrigin,
    user_data: UserDataMap,
    green: GreenNode,
    /// The parsed contents of lazily parseable leaves, by their offsets.
    lazy_leaves: Mutex<FxHashMap<TextSize, GreenNode>>,
}

impl TreeRoot {
    pub fn tree_id(&self) -> TreeId {
        self.origin.tree_id()
    }

    pub fn file_id(&self) -> Option<FileId> {
        self.origin.file_id()
    }

    pub fn origin(&self) -> &TreeOrigin {
        &self.origin
    }

    pub fn user_data(&self) -> &UserDataMap {
        &self.user_data
    }

    pub fn green(&self) -> &GreenNode {
        &self.green
    }
}

impl fmt::Debug for TreeRoot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TreeRoot")
            .field("origin", &self.origin)
            .finish_non_exhaustive()
    }
}

struct NodeData {
    root: Arc<TreeRoot>,
    parent: Option<SyntaxNode>,
    green: GreenNode,
    index: u32,
    offset: TextSize,
}

/// A node of the red tree: a green node together with its absolute position and parent.
#[derive(Clone)]
pub struct SyntaxNode(Arc<NodeData>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Next,
    Prev,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WalkEvent<T> {
    Enter(T),
    Leave(T),
}

/// The tokens at an offset: none (empty tree), a single one, or two when the offset is the
/// boundary between them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenAtOffset<T> {
    None,
    Single(T),
    Between(T, T),
}

impl<T> TokenAtOffset<T> {
    pub fn left_biased(self) -> Option<T> {
        match self {
            TokenAtOffset::None => None,
            TokenAtOffset::Single(token) => Some(token),
            TokenAtOffset::Between(left, _) => Some(left),
        }
    }

    pub fn right_biased(self) -> Option<T> {
        match self {
            TokenAtOffset::None => None,
            TokenAtOffset::Single(token) => Some(token),
            TokenAtOffset::Between(_, right) => Some(right),
        }
    }
}

impl<T> Iterator for TokenAtOffset<T> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        match std::mem::replace(self, TokenAtOffset::None) {
            TokenAtOffset::None => None,
            TokenAtOffset::Single(token) => Some(token),
            TokenAtOffset::Between(left, right) => {
                *self = TokenAtOffset::Single(right);
                Some(left)
            }
        }
    }
}

impl SyntaxNode {
    pub fn new_root(green: GreenNode, origin: TreeOrigin) -> SyntaxNode {
        let root = Arc::new(TreeRoot {
            origin,
            user_data: UserDataMap::new(),
            green: green.clone(),
            lazy_leaves: Mutex::default(),
        });
        SyntaxNode(Arc::new(NodeData {
            root,
            parent: None,
            green,
            index: 0,
            offset: TextSize::ZERO,
        }))
    }

    /// The root of a fresh synthetic tree, e.g. one built by a PSI factory.
    pub fn new_detached(green: GreenNode) -> SyntaxNode {
        SyntaxNode::new_root(green, TreeOrigin::synthetic())
    }

    fn new_child(&self, index: usize, offset: TextSize, green: GreenNode) -> SyntaxNode {
        SyntaxNode(Arc::new(NodeData {
            root: self.0.root.clone(),
            parent: Some(self.clone()),
            green,
            index: index as u32,
            offset,
        }))
    }

    pub(crate) fn child_element(&self, index: usize) -> Option<SyntaxElement> {
        let child = self.green().children().get(index)?;
        let offset = self.0.offset + child.rel_offset;
        Some(match &child.element {
            GreenElement::Node(node) => self.new_child(index, offset, node.clone()).into(),
            GreenElement::Token(token) => SyntaxToken {
                parent: self.clone(),
                green: token.clone(),
                index: index as u32,
                offset,
            }
            .into(),
        })
    }

    fn child_node(&self, mut indices: impl Iterator<Item = usize>) -> Option<SyntaxNode> {
        let children = self.green().children();
        indices.find_map(|index| {
            let child = &children[index];
            let node = child.element.as_node()?;
            Some(self.new_child(index, self.0.offset + child.rel_offset, node.clone()))
        })
    }

    pub fn kind(&self) -> RawSyntaxKind {
        self.0.green.kind()
    }

    pub fn green(&self) -> &GreenNode {
        &self.0.green
    }

    pub fn tree_root(&self) -> &TreeRoot {
        &self.0.root
    }

    pub fn tree_id(&self) -> TreeId {
        self.0.root.tree_id()
    }

    pub fn file_id(&self) -> Option<FileId> {
        self.0.root.file_id()
    }

    pub fn origin(&self) -> &TreeOrigin {
        self.0.root.origin()
    }

    pub fn node_key(&self) -> NodeKey {
        NodeKey {
            tree_id: self.tree_id(),
            ptr: SyntaxNodePtr::new(self),
        }
    }

    pub fn offset(&self) -> TextSize {
        self.0.offset
    }

    pub fn text_range(&self) -> TextRange {
        TextRange::at(self.0.offset, self.0.green.text_len())
    }

    pub fn text(&self) -> String {
        self.0.green.text()
    }

    pub fn error_message(&self) -> Option<&str> {
        self.0.green.error_message()
    }

    /// The index of this node among the children (including tokens) of its parent.
    pub fn index(&self) -> usize {
        self.0.index as usize
    }

    pub fn parent(&self) -> Option<SyntaxNode> {
        self.0.parent.clone()
    }

    pub fn is_root(&self) -> bool {
        self.0.parent.is_none()
    }

    pub fn root(&self) -> SyntaxNode {
        iter::successors(Some(self.clone()), SyntaxNode::parent)
            .last()
            .unwrap_or_else(|| self.clone())
    }

    /// This node and all its ancestors, innermost first.
    pub fn ancestors(&self) -> impl Iterator<Item = SyntaxNode> + use<> {
        iter::successors(Some(self.clone()), SyntaxNode::parent)
    }

    pub fn children(&self) -> SyntaxNodeChildren {
        SyntaxNodeChildren {
            parent: self.clone(),
            next: 0,
        }
    }

    pub fn children_with_tokens(&self) -> SyntaxElementChildren {
        SyntaxElementChildren {
            parent: self.clone(),
            next: 0,
        }
    }

    pub fn first_child(&self) -> Option<SyntaxNode> {
        self.child_node(0..self.green().children().len())
    }

    pub fn last_child(&self) -> Option<SyntaxNode> {
        self.child_node((0..self.green().children().len()).rev())
    }

    pub fn first_child_or_token(&self) -> Option<SyntaxElement> {
        self.child_element(0)
    }

    pub fn last_child_or_token(&self) -> Option<SyntaxElement> {
        let len = self.green().children().len();
        self.child_element(len.checked_sub(1)?)
    }

    pub fn next_sibling(&self) -> Option<SyntaxNode> {
        let parent = self.0.parent.as_ref()?;
        parent.child_node(self.index() + 1..parent.green().children().len())
    }

    pub fn prev_sibling(&self) -> Option<SyntaxNode> {
        let parent = self.0.parent.as_ref()?;
        parent.child_node((0..self.index()).rev())
    }

    pub fn next_sibling_or_token(&self) -> Option<SyntaxElement> {
        self.0.parent.as_ref()?.child_element(self.index() + 1)
    }

    pub fn prev_sibling_or_token(&self) -> Option<SyntaxElement> {
        self.0
            .parent
            .as_ref()?
            .child_element(self.index().checked_sub(1)?)
    }

    /// This node followed by its sibling nodes in `direction`.
    pub fn siblings(&self, direction: Direction) -> impl Iterator<Item = SyntaxNode> + use<> {
        iter::successors(Some(self.clone()), move |node| match direction {
            Direction::Next => node.next_sibling(),
            Direction::Prev => node.prev_sibling(),
        })
    }

    /// This node followed by its sibling nodes and tokens in `direction`.
    pub fn siblings_with_tokens(
        &self,
        direction: Direction,
    ) -> impl Iterator<Item = SyntaxElement> + use<> {
        SyntaxElement::from(self.clone()).siblings_with_tokens(direction)
    }

    pub fn first_token(&self) -> Option<SyntaxToken> {
        self.children_with_tokens().find_map(|child| match child {
            SyntaxElement::Node(node) => node.first_token(),
            SyntaxElement::Token(token) => Some(token),
        })
    }

    pub fn last_token(&self) -> Option<SyntaxToken> {
        let len = self.green().children().len();
        (0..len)
            .rev()
            .find_map(|index| match self.child_element(index)? {
                SyntaxElement::Node(node) => node.last_token(),
                SyntaxElement::Token(token) => Some(token),
            })
    }

    pub fn preorder(&self) -> Preorder {
        Preorder {
            start: self.clone(),
            next: Some(WalkEvent::Enter(self.clone())),
        }
    }

    pub fn preorder_with_tokens(&self) -> PreorderWithTokens {
        PreorderWithTokens {
            start: self.clone(),
            next: Some(WalkEvent::Enter(self.clone().into())),
            expand_lazy_leaves: false,
        }
    }

    /// This node and all its descendant nodes in preorder.
    pub fn descendants(&self) -> impl Iterator<Item = SyntaxNode> + use<> {
        self.preorder().filter_map(|event| match event {
            WalkEvent::Enter(node) => Some(node),
            WalkEvent::Leave(_) => None,
        })
    }

    /// This node and all its descendant nodes and tokens in preorder, like IntelliJ's PSI
    /// traversal: lazily parseable leaves (doc comments) are replaced by their parsed contents,
    /// which are traversed as well.
    pub fn descendants_with_tokens(&self) -> impl Iterator<Item = SyntaxElement> + use<> {
        PreorderWithTokens {
            expand_lazy_leaves: true,
            ..self.preorder_with_tokens()
        }
        .filter_map(|event| match event {
            WalkEvent::Enter(element) => Some(element),
            WalkEvent::Leave(_) => None,
        })
    }

    pub fn token_at_offset(&self, offset: TextSize) -> TokenAtOffset<SyntaxToken> {
        let range = self.text_range();
        if range.is_empty() || !range.contains_inclusive(offset) {
            return TokenAtOffset::None;
        }
        let children = self.green().children();
        let mut children = self
            .child_indices_covering(TextRange::empty(offset))
            .filter(|&index| !children[index].rel_range().is_empty())
            .filter_map(|index| self.child_element(index));
        let Some(left) = children.next() else {
            return TokenAtOffset::None;
        };
        let left = left.token_at_offset(offset);
        match children.next().map(|right| right.token_at_offset(offset)) {
            Some(right) => match (left.left_biased(), right.right_biased()) {
                (Some(left), Some(right)) => TokenAtOffset::Between(left, right),
                (left, right) => left
                    .or(right)
                    .map_or(TokenAtOffset::None, TokenAtOffset::Single),
            },
            None => left,
        }
    }

    /// The smallest element whose range covers `range`.
    pub fn covering_element(&self, range: TextRange) -> SyntaxElement {
        let mut node = self.clone();
        loop {
            let child = node
                .child_or_token_at_range(range)
                .filter(|child| child.text_range().contains_range(range));
            match child {
                Some(SyntaxElement::Node(child)) => node = child,
                Some(token @ SyntaxElement::Token(_)) => return token,
                None => return node.into(),
            }
        }
    }

    /// The child whose range covers `range`, if any. For an empty range on the boundary of two
    /// children, the child starting at the range wins.
    pub fn child_or_token_at_range(&self, range: TextRange) -> Option<SyntaxElement> {
        let index = self.child_indices_covering(range).last()?;
        self.child_element(index)
    }

    /// Indices of the children whose ranges contain `range`, in order.
    pub(crate) fn child_indices_covering(
        &self,
        range: TextRange,
    ) -> impl Iterator<Item = usize> + '_ {
        let rel_range = range.checked_sub(self.0.offset);
        let children = self.green().children();
        let first = rel_range.map_or(children.len(), |rel_range| {
            children.partition_point(|child| child.rel_range().end() < rel_range.end())
        });
        children[first..]
            .iter()
            .enumerate()
            .take_while(move |(_, child)| {
                rel_range.is_some_and(|rel_range| child.rel_offset <= rel_range.start())
            })
            .filter(move |(_, child)| {
                rel_range.is_some_and(|rel_range| child.rel_range().contains_range(rel_range))
            })
            .map(move |(index, _)| first + index)
    }

    /// Writes an indented tree dump, rendering kinds with `kind_name`.
    pub fn debug_dump(&self, kind_name: &dyn Fn(RawSyntaxKind) -> String) -> String {
        let mut buffer = String::new();
        let mut indent = 0;
        for event in self.preorder_with_tokens() {
            match event {
                WalkEvent::Enter(element) => {
                    buffer.push_str(&"  ".repeat(indent));
                    buffer.push_str(&kind_name(element.kind()));
                    buffer.push_str(&format!("@{:?}", element.text_range()));
                    match &element {
                        SyntaxElement::Node(node) => {
                            if let Some(message) = node.error_message() {
                                buffer.push_str(&format!(" {message:?}"));
                            }
                            indent += 1;
                        }
                        SyntaxElement::Token(token) => {
                            buffer.push_str(&format!(" {:?}", token.text()));
                        }
                    }
                    buffer.push('\n');
                }
                WalkEvent::Leave(SyntaxElement::Node(_)) => indent -= 1,
                WalkEvent::Leave(SyntaxElement::Token(_)) => {}
            }
        }
        buffer
    }

    fn identity(&self) -> (usize, usize, TextSize, u32) {
        (
            Arc::as_ptr(&self.0.root) as usize,
            self.0.green.addr(),
            self.0.offset,
            self.0.index,
        )
    }

    /// Whether both nodes belong to the same tree instance.
    pub fn is_in_same_tree(&self, other: &SyntaxNode) -> bool {
        Arc::ptr_eq(&self.0.root, &other.0.root)
    }
}

impl PartialEq for SyntaxNode {
    fn eq(&self, other: &SyntaxNode) -> bool {
        self.identity() == other.identity()
    }
}

impl Eq for SyntaxNode {}

impl Hash for SyntaxNode {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.identity().hash(state);
    }
}

impl fmt::Debug for SyntaxNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}@{:?}", self.kind(), self.text_range())
    }
}

impl fmt::Display for SyntaxNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text())
    }
}

/// A leaf of the red tree.
#[derive(Clone)]
pub struct SyntaxToken {
    parent: SyntaxNode,
    green: GreenToken,
    index: u32,
    offset: TextSize,
}

impl SyntaxToken {
    pub fn kind(&self) -> RawSyntaxKind {
        self.green.kind()
    }

    pub fn green(&self) -> &GreenToken {
        &self.green
    }

    pub fn text(&self) -> &str {
        self.green.text()
    }

    pub fn text_range(&self) -> TextRange {
        TextRange::at(self.offset, self.green.text_len())
    }

    pub fn index(&self) -> usize {
        self.index as usize
    }

    pub fn parent(&self) -> Option<SyntaxNode> {
        Some(self.parent.clone())
    }

    /// The ancestors of the token, starting with its parent.
    pub fn parent_ancestors(&self) -> impl Iterator<Item = SyntaxNode> + use<> {
        self.parent.ancestors()
    }

    pub fn tree_root(&self) -> &TreeRoot {
        self.parent.tree_root()
    }

    pub fn tree_id(&self) -> TreeId {
        self.parent.tree_id()
    }

    pub fn file_id(&self) -> Option<FileId> {
        self.parent.file_id()
    }

    pub fn next_sibling_or_token(&self) -> Option<SyntaxElement> {
        self.parent.child_element(self.index() + 1)
    }

    pub fn prev_sibling_or_token(&self) -> Option<SyntaxElement> {
        self.parent.child_element(self.index().checked_sub(1)?)
    }

    pub fn siblings_with_tokens(
        &self,
        direction: Direction,
    ) -> impl Iterator<Item = SyntaxElement> + use<> {
        SyntaxElement::from(self.clone()).siblings_with_tokens(direction)
    }

    /// The next token in the whole tree, IntelliJ's `PsiTreeUtil.nextLeaf`.
    pub fn next_token(&self) -> Option<SyntaxToken> {
        SyntaxElement::from(self.clone()).next_token()
    }

    /// The composite a lazily parseable leaf stands for (IntelliJ's `LazyParseablePsiElement`,
    /// like a doc comment): a node of the token's kind and range below the token's parent, whose
    /// contents `parse` builds from the token. The contents are parsed once per tree, so the
    /// node keeps its identity across calls.
    pub fn lazy_contents(
        &self,
        parse: impl FnOnce(&GreenToken) -> Option<GreenNode>,
    ) -> Option<SyntaxNode> {
        let lazy_leaves = &self.tree_root().lazy_leaves;
        let cached = lazy_leaves.lock().get(&self.offset).cloned();
        let green = match cached {
            Some(green) => green,
            None => {
                let green = parse(&self.green).filter(|it| {
                    it.kind() == self.kind() && it.text_len() == self.green.text_len()
                })?;
                lazy_leaves
                    .lock()
                    .entry(self.offset)
                    .or_insert(green)
                    .clone()
            }
        };
        Some(self.parent.new_child(self.index(), self.offset, green))
    }

    /// The previous token in the whole tree, IntelliJ's `PsiTreeUtil.prevLeaf`.
    pub fn prev_token(&self) -> Option<SyntaxToken> {
        SyntaxElement::from(self.clone()).prev_token()
    }

    fn identity(&self) -> (usize, usize, TextSize, u32) {
        (
            Arc::as_ptr(&self.parent.0.root) as usize,
            self.green.addr(),
            self.offset,
            self.index,
        )
    }
}

impl PartialEq for SyntaxToken {
    fn eq(&self, other: &SyntaxToken) -> bool {
        self.identity() == other.identity()
    }
}

impl Eq for SyntaxToken {}

impl Hash for SyntaxToken {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.identity().hash(state);
    }
}

impl fmt::Debug for SyntaxToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:?}@{:?} {:?}",
            self.kind(),
            self.text_range(),
            self.text()
        )
    }
}

impl fmt::Display for SyntaxToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SyntaxElement {
    Node(SyntaxNode),
    Token(SyntaxToken),
}

impl SyntaxElement {
    pub fn kind(&self) -> RawSyntaxKind {
        match self {
            SyntaxElement::Node(node) => node.kind(),
            SyntaxElement::Token(token) => token.kind(),
        }
    }

    pub fn text_range(&self) -> TextRange {
        match self {
            SyntaxElement::Node(node) => node.text_range(),
            SyntaxElement::Token(token) => token.text_range(),
        }
    }

    pub fn text(&self) -> String {
        match self {
            SyntaxElement::Node(node) => node.text(),
            SyntaxElement::Token(token) => token.text().to_owned(),
        }
    }

    pub fn green(&self) -> GreenElement {
        match self {
            SyntaxElement::Node(node) => node.green().clone().into(),
            SyntaxElement::Token(token) => token.green().clone().into(),
        }
    }

    pub fn parent(&self) -> Option<SyntaxNode> {
        match self {
            SyntaxElement::Node(node) => node.parent(),
            SyntaxElement::Token(token) => token.parent(),
        }
    }

    pub fn index(&self) -> usize {
        match self {
            SyntaxElement::Node(node) => node.index(),
            SyntaxElement::Token(token) => token.index(),
        }
    }

    pub fn tree_root(&self) -> &TreeRoot {
        match self {
            SyntaxElement::Node(node) => node.tree_root(),
            SyntaxElement::Token(token) => token.tree_root(),
        }
    }

    pub fn tree_id(&self) -> TreeId {
        self.tree_root().tree_id()
    }

    pub fn file_id(&self) -> Option<FileId> {
        self.tree_root().file_id()
    }

    /// The node holding the tree of this element: the node itself or the token's parent.
    fn owner(&self) -> &SyntaxNode {
        match self {
            SyntaxElement::Node(node) => node,
            SyntaxElement::Token(token) => &token.parent,
        }
    }

    pub fn is_in_same_tree(&self, other: &SyntaxNode) -> bool {
        self.owner().is_in_same_tree(other)
    }

    pub fn as_node(&self) -> Option<&SyntaxNode> {
        match self {
            SyntaxElement::Node(node) => Some(node),
            SyntaxElement::Token(_) => None,
        }
    }

    pub fn as_token(&self) -> Option<&SyntaxToken> {
        match self {
            SyntaxElement::Node(_) => None,
            SyntaxElement::Token(token) => Some(token),
        }
    }

    pub fn into_node(self) -> Option<SyntaxNode> {
        match self {
            SyntaxElement::Node(node) => Some(node),
            SyntaxElement::Token(_) => None,
        }
    }

    pub fn into_token(self) -> Option<SyntaxToken> {
        match self {
            SyntaxElement::Node(_) => None,
            SyntaxElement::Token(token) => Some(token),
        }
    }

    pub fn next_sibling_or_token(&self) -> Option<SyntaxElement> {
        match self {
            SyntaxElement::Node(node) => node.next_sibling_or_token(),
            SyntaxElement::Token(token) => token.next_sibling_or_token(),
        }
    }

    pub fn prev_sibling_or_token(&self) -> Option<SyntaxElement> {
        match self {
            SyntaxElement::Node(node) => node.prev_sibling_or_token(),
            SyntaxElement::Token(token) => token.prev_sibling_or_token(),
        }
    }

    /// This element followed by its siblings in `direction`.
    pub fn siblings_with_tokens(
        &self,
        direction: Direction,
    ) -> impl Iterator<Item = SyntaxElement> + use<> {
        iter::successors(Some(self.clone()), move |element| match direction {
            Direction::Next => element.next_sibling_or_token(),
            Direction::Prev => element.prev_sibling_or_token(),
        })
    }

    pub fn token_at_offset(&self, offset: TextSize) -> TokenAtOffset<SyntaxToken> {
        match self {
            SyntaxElement::Node(node) => node.token_at_offset(offset),
            SyntaxElement::Token(token) if token.text_range().contains_inclusive(offset) => {
                TokenAtOffset::Single(token.clone())
            }
            SyntaxElement::Token(_) => TokenAtOffset::None,
        }
    }

    /// The first token of the tree following this element.
    pub fn next_token(&self) -> Option<SyntaxToken> {
        let mut element = self.clone();
        loop {
            match element.next_sibling_or_token() {
                Some(next) => {
                    match &next {
                        SyntaxElement::Token(token) => return Some(token.clone()),
                        SyntaxElement::Node(node) => {
                            if let Some(token) = node.first_token() {
                                return Some(token);
                            }
                        }
                    }
                    element = next;
                }
                None => element = element.parent()?.into(),
            }
        }
    }

    /// The last token of the tree preceding this element.
    pub fn prev_token(&self) -> Option<SyntaxToken> {
        let mut element = self.clone();
        loop {
            match element.prev_sibling_or_token() {
                Some(prev) => {
                    match &prev {
                        SyntaxElement::Token(token) => return Some(token.clone()),
                        SyntaxElement::Node(node) => {
                            if let Some(token) = node.last_token() {
                                return Some(token);
                            }
                        }
                    }
                    element = prev;
                }
                None => element = element.parent()?.into(),
            }
        }
    }
}

impl From<SyntaxNode> for SyntaxElement {
    fn from(node: SyntaxNode) -> SyntaxElement {
        SyntaxElement::Node(node)
    }
}

impl From<SyntaxToken> for SyntaxElement {
    fn from(token: SyntaxToken) -> SyntaxElement {
        SyntaxElement::Token(token)
    }
}

impl fmt::Display for SyntaxElement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SyntaxElement::Node(node) => fmt::Display::fmt(node, f),
            SyntaxElement::Token(token) => fmt::Display::fmt(token, f),
        }
    }
}

/// The child nodes of a node, skipping tokens.
#[derive(Debug, Clone)]
pub struct SyntaxNodeChildren {
    parent: SyntaxNode,
    next: usize,
}

impl Iterator for SyntaxNodeChildren {
    type Item = SyntaxNode;

    fn next(&mut self) -> Option<SyntaxNode> {
        let children = self.parent.green().children();
        while self.next < children.len() {
            let index = self.next;
            self.next += 1;
            let child = &children[index];
            if let GreenElement::Node(node) = &child.element {
                let offset = self.parent.0.offset + child.rel_offset;
                return Some(self.parent.new_child(index, offset, node.clone()));
            }
        }
        None
    }
}

/// The child nodes and tokens of a node.
#[derive(Debug, Clone)]
pub struct SyntaxElementChildren {
    parent: SyntaxNode,
    next: usize,
}

impl Iterator for SyntaxElementChildren {
    type Item = SyntaxElement;

    fn next(&mut self) -> Option<SyntaxElement> {
        let element = self.parent.child_element(self.next)?;
        self.next += 1;
        Some(element)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self
            .parent
            .green()
            .children()
            .len()
            .saturating_sub(self.next);
        (remaining, Some(remaining))
    }
}

pub struct Preorder {
    start: SyntaxNode,
    next: Option<WalkEvent<SyntaxNode>>,
}

impl Iterator for Preorder {
    type Item = WalkEvent<SyntaxNode>;

    fn next(&mut self) -> Option<WalkEvent<SyntaxNode>> {
        let event = self.next.take()?;
        self.next = match &event {
            WalkEvent::Enter(node) => Some(match node.first_child() {
                Some(child) => WalkEvent::Enter(child),
                None => WalkEvent::Leave(node.clone()),
            }),
            WalkEvent::Leave(node) => {
                if *node == self.start {
                    None
                } else {
                    match node.next_sibling() {
                        Some(sibling) => Some(WalkEvent::Enter(sibling)),
                        None => node.parent().map(WalkEvent::Leave),
                    }
                }
            }
        };
        Some(event)
    }
}

pub struct PreorderWithTokens {
    start: SyntaxNode,
    next: Option<WalkEvent<SyntaxElement>>,
    expand_lazy_leaves: bool,
}

impl Iterator for PreorderWithTokens {
    type Item = WalkEvent<SyntaxElement>;

    fn next(&mut self) -> Option<WalkEvent<SyntaxElement>> {
        let mut event = self.next.take()?;
        if self.expand_lazy_leaves
            && let WalkEvent::Enter(SyntaxElement::Token(token)) = &event
            && let Some(contents) = RsDocCommentElementType::contents(token)
        {
            event = WalkEvent::Enter(contents.into());
        }
        self.next = match &event {
            WalkEvent::Enter(element) => Some(match element {
                SyntaxElement::Node(node) => match node.first_child_or_token() {
                    Some(child) => WalkEvent::Enter(child),
                    None => WalkEvent::Leave(element.clone()),
                },
                SyntaxElement::Token(_) => WalkEvent::Leave(element.clone()),
            }),
            WalkEvent::Leave(element) => {
                if element.as_node() == Some(&self.start) {
                    None
                } else {
                    match element.next_sibling_or_token() {
                        Some(sibling) => Some(WalkEvent::Enter(sibling)),
                        None => element
                            .parent()
                            .map(|parent| WalkEvent::Leave(parent.into())),
                    }
                }
            }
        };
        Some(event)
    }
}

#[cfg(test)]
mod tests {
    use rover_base::user_data::Key;

    use super::*;
    use crate::green::GreenNodeBuilder;
    use crate::green::tests::{COMMA, IDENT, ITEM, LIST, ROOT, WHITESPACE, sample_tree};

    fn tree() -> SyntaxNode {
        SyntaxNode::new_root(sample_tree(), TreeOrigin::Physical(FileId(7)))
    }

    fn offset(offset: u32) -> TextSize {
        TextSize::new(offset)
    }

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(offset(start), offset(end))
    }

    #[test]
    fn round_trips_text_and_ranges() {
        let root = tree();
        assert_eq!(root.text(), "a, b c");
        assert_eq!(root.to_string(), "a, b c");
        let tokens: String = root
            .descendants_with_tokens()
            .filter_map(SyntaxElement::into_token)
            .map(|token| token.text().to_owned())
            .collect();
        assert_eq!(tokens, "a, b c");
        let ranges: Vec<_> = root.descendants().map(|node| node.text_range()).collect();
        assert_eq!(ranges, [range(0, 6), range(0, 4), range(0, 1), range(3, 4)]);
    }

    #[test]
    fn navigation() {
        let root = tree();
        let list = root.first_child().unwrap();
        assert_eq!(list.kind(), LIST);
        assert_eq!(list.parent(), Some(root.clone()));
        assert_eq!(root.last_child(), Some(list.clone()));
        let items: Vec<_> = list.children().collect();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].next_sibling(), Some(items[1].clone()));
        assert_eq!(items[1].prev_sibling(), Some(items[0].clone()));
        assert_eq!(items[1].next_sibling(), None);
        assert_eq!(items[0].next_sibling_or_token().unwrap().kind(), COMMA);
        let siblings: Vec<_> = items[0]
            .siblings_with_tokens(Direction::Next)
            .map(|element| element.kind())
            .collect();
        assert_eq!(siblings, [ITEM, COMMA, WHITESPACE, ITEM]);
        let back: Vec<_> = items[1].siblings(Direction::Prev).collect();
        assert_eq!(back, [items[1].clone(), items[0].clone()]);
        let ancestors: Vec<_> = items[1].ancestors().map(|node| node.kind()).collect();
        assert_eq!(ancestors, [ITEM, LIST, ROOT]);
        assert_eq!(items[1].root(), root);
        assert_eq!(root.first_token().unwrap().text(), "a");
        assert_eq!(root.last_token().unwrap().text(), "c");
        let b = items[1].first_token().unwrap();
        assert_eq!(b.prev_token().unwrap().text(), " ");
        assert_eq!(b.next_token().unwrap().text(), " ");
        assert_eq!(b.next_token().unwrap().next_token().unwrap().text(), "c");
        assert_eq!(root.last_token().unwrap().next_token(), None);
        assert_eq!(b.parent_ancestors().count(), 3);
    }

    #[test]
    fn preorder_events_are_balanced() {
        let root = tree();
        let events: Vec<_> = root
            .first_child()
            .unwrap()
            .preorder()
            .map(|event| match event {
                WalkEvent::Enter(node) => format!("+{}", node.text()),
                WalkEvent::Leave(node) => format!("-{}", node.text()),
            })
            .collect();
        assert_eq!(events, ["+a, b", "+a", "-a", "+b", "-b", "-a, b"]);
        assert_eq!(root.preorder_with_tokens().count(), 2 * 10);
    }

    #[test]
    fn token_at_offset() {
        let root = tree();
        let texts = |offset_value: u32| -> Vec<String> {
            root.token_at_offset(offset(offset_value))
                .map(|token| token.text().to_owned())
                .collect()
        };
        assert_eq!(texts(0), ["a"]);
        assert_eq!(texts(1), ["a", ","]);
        assert_eq!(texts(3), [" ", "b"]);
        assert_eq!(texts(6), ["c"]);
        assert!(texts(7).is_empty());
        assert_eq!(
            root.token_at_offset(offset(1))
                .right_biased()
                .unwrap()
                .kind(),
            COMMA
        );
    }

    #[test]
    fn covering_element() {
        let root = tree();
        assert_eq!(root.covering_element(range(0, 1)).kind(), IDENT);
        assert_eq!(root.covering_element(range(0, 2)).kind(), LIST);
        assert_eq!(root.covering_element(range(3, 4)).kind(), IDENT);
        assert_eq!(root.covering_element(range(2, 6)).kind(), ROOT);
        assert_eq!(
            root.covering_element(range(3, 3))
                .as_token()
                .unwrap()
                .text(),
            "b"
        );
        assert_eq!(
            root.child_or_token_at_range(range(5, 6)).unwrap().kind(),
            IDENT
        );
    }

    #[test]
    fn tree_origin_and_identity() {
        let root = tree();
        assert_eq!(root.tree_id(), TreeId::from_file(FileId(7)));
        assert_eq!(root.file_id(), Some(FileId(7)));
        let item = root.descendants().nth(2).unwrap();
        assert_eq!(item.file_id(), Some(FileId(7)));
        assert_eq!(item.node_key().tree_id, root.tree_id());
        assert_eq!(item.node_key().ptr.range, range(0, 1));

        let call_ptr = SyntaxNodePtr::new(&item);
        let expansion = SyntaxNode::new_root(
            sample_tree(),
            TreeOrigin::MacroExpansion {
                tree_id: TreeId::next_ephemeral(),
                file_id: None,
                call_tree: root.tree_id(),
                call_ptr,
            },
        );
        assert!(!expansion.tree_id().is_physical());
        assert_eq!(expansion.file_id(), None);
        assert!(matches!(
            expansion.origin(),
            TreeOrigin::MacroExpansion { call_tree, .. } if *call_tree == root.tree_id()
        ));
        let fragment = TreeOrigin::CodeFragment {
            tree_id: TreeId::next_ephemeral(),
            context_tree: root.tree_id(),
            context_ptr: call_ptr,
            kind: CodeFragmentKind::Expression,
        };
        assert_eq!(fragment.file_id(), None);
        let doctest = TreeOrigin::Doctest {
            tree_id: TreeId::next_ephemeral(),
            host_file: FileId(7),
            host_range: range(0, 6),
        };
        assert_ne!(doctest.tree_id(), fragment.tree_id());

        let same_tree_twice = (root.first_child().unwrap(), root.first_child().unwrap());
        assert_eq!(same_tree_twice.0, same_tree_twice.1);
        assert_ne!(root.first_child().unwrap(), tree().first_child().unwrap());
    }

    #[test]
    fn user_data_is_per_tree() {
        const KEY: Key<u32> = Key::new("test");
        let root = tree();
        let item = root.descendants().nth(2).unwrap();
        item.tree_root().user_data().put(&KEY, 42);
        assert_eq!(root.tree_root().user_data().get(&KEY).as_deref(), Some(&42));
        assert_eq!(tree().tree_root().user_data().get(&KEY), None);
    }

    #[test]
    fn empty_nodes() {
        let mut builder = GreenNodeBuilder::new();
        builder.start_node(ROOT);
        builder.start_node(LIST);
        builder.finish_node();
        builder.token(IDENT, "x");
        builder.finish_node();
        let root = SyntaxNode::new_detached(builder.finish().unwrap());
        assert_eq!(root.first_child().unwrap().text_range(), range(0, 0));
        assert_eq!(root.first_child().unwrap().first_token(), None);
        assert_eq!(root.first_token().unwrap().text(), "x");
        assert_eq!(root.covering_element(range(0, 0)).kind(), IDENT);
        let empty = SyntaxNode::new_detached(GreenNode::new(ROOT, []));
        assert_eq!(empty.token_at_offset(offset(0)), TokenAtOffset::None);
    }
}
