use std::collections::hash_map::Entry;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::OnceLock;

use rover_base::text::{TextRange, TextSize};
use rustc_hash::{FxHashMap, FxHasher};
use smol_str::SmolStr;
use triomphe::Arc;

/// The untyped kind of a syntax element. Both the Rust `SyntaxKind` and the TOML
/// `TomlSyntaxKind` convert to and from this representation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RawSyntaxKind(pub u16);

impl RawSyntaxKind {
    pub const fn new(raw: u16) -> RawSyntaxKind {
        RawSyntaxKind(raw)
    }

    pub const fn raw(self) -> u16 {
        self.0
    }
}

impl From<u16> for RawSyntaxKind {
    fn from(raw: u16) -> RawSyntaxKind {
        RawSyntaxKind(raw)
    }
}

/// An immutable leaf of the green tree.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct GreenToken(Arc<GreenTokenData>);

#[derive(PartialEq, Eq, Hash)]
struct GreenTokenData {
    kind: RawSyntaxKind,
    text: SmolStr,
}

impl GreenToken {
    pub fn new(kind: RawSyntaxKind, text: impl Into<SmolStr>) -> GreenToken {
        GreenToken(Arc::new(GreenTokenData {
            kind,
            text: text.into(),
        }))
    }

    pub fn kind(&self) -> RawSyntaxKind {
        self.0.kind
    }

    pub fn text(&self) -> &str {
        &self.0.text
    }

    pub fn text_len(&self) -> TextSize {
        TextSize::of(&self.0.text)
    }

    pub fn ptr_eq(&self, other: &GreenToken) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn addr(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }
}

impl fmt::Debug for GreenToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} {:?}", self.kind(), self.text())
    }
}

/// A child of a [`GreenNode`] together with its offset relative to the start of the parent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GreenChild {
    pub rel_offset: TextSize,
    pub element: GreenElement,
}

impl GreenChild {
    pub fn rel_range(&self) -> TextRange {
        TextRange::at(self.rel_offset, self.element.text_len())
    }
}

/// Parses the contents of a lazy node into a node of the same kind and text.
pub type LazyParser = fn(&GreenLazyNode) -> Option<GreenNode>;

/// The unparsed payload of a chameleon node: its text and the lexemes it was collapsed from,
/// parsed on first access to its children.
pub struct GreenLazyNode {
    kind: RawSyntaxKind,
    text: Box<str>,
    lexemes: Box<[(RawSyntaxKind, TextSize)]>,
    parser: LazyParser,
    parsed: OnceLock<Box<[GreenChild]>>,
}

impl GreenLazyNode {
    pub fn kind(&self) -> RawSyntaxKind {
        self.kind
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The lexemes (kind and length) the node text consists of, including trivia.
    pub fn lexemes(&self) -> &[(RawSyntaxKind, TextSize)] {
        &self.lexemes
    }

    pub fn is_parsed(&self) -> bool {
        self.parsed.get().is_some()
    }

    fn children(&self) -> &[GreenChild] {
        self.parsed.get_or_init(|| match (self.parser)(self) {
            Some(node)
                if node.kind() == self.kind && node.text_len() == TextSize::of(&self.text) =>
            {
                node.into_children()
            }
            parsed => {
                if parsed.is_some() {
                    tracing::error!(
                        "lazy parser for {:?} produced a node of different kind or length",
                        self.kind
                    );
                }
                self.flat_children()
            }
        })
    }

    fn flat_children(&self) -> Box<[GreenChild]> {
        let mut offset = TextSize::ZERO;
        let mut children = Vec::with_capacity(self.lexemes.len());
        for &(kind, len) in self.lexemes.iter() {
            let range = TextRange::at(offset, len);
            children.push(GreenChild {
                rel_offset: offset,
                element: GreenToken::new(kind, &self.text[range]).into(),
            });
            offset += len;
        }
        children.into_boxed_slice()
    }
}

impl fmt::Debug for GreenLazyNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GreenLazyNode")
            .field("kind", &self.kind)
            .field("text", &self.text)
            .field("parsed", &self.is_parsed())
            .finish()
    }
}

enum NodeExtra {
    Error(SmolStr),
    Lazy(GreenLazyNode),
}

struct GreenNodeData {
    kind: RawSyntaxKind,
    text_len: TextSize,
    children: Box<[GreenChild]>,
    extra: Option<Box<NodeExtra>>,
}

/// An immutable, position independent and structurally shared interior node of the green tree.
#[derive(Clone)]
pub struct GreenNode(Arc<GreenNodeData>);

impl GreenNode {
    pub fn new(kind: RawSyntaxKind, children: impl IntoIterator<Item = GreenElement>) -> GreenNode {
        GreenNode::with_extra(kind, children, None)
    }

    /// An error node (IntelliJ's `PsiErrorElement`) carrying its error message.
    pub fn new_error(
        kind: RawSyntaxKind,
        message: impl Into<SmolStr>,
        children: impl IntoIterator<Item = GreenElement>,
    ) -> GreenNode {
        GreenNode::with_extra(kind, children, Some(NodeExtra::Error(message.into())))
    }

    /// A chameleon node whose children are only parsed (with `parser`) when first requested.
    /// `lexemes` must cover `text` exactly.
    pub fn new_lazy(
        kind: RawSyntaxKind,
        text: &str,
        lexemes: impl IntoIterator<Item = (RawSyntaxKind, TextSize)>,
        parser: LazyParser,
    ) -> GreenNode {
        let lexemes: Box<[_]> = lexemes.into_iter().collect();
        debug_assert_eq!(
            lexemes.iter().map(|&(_, len)| len).sum::<TextSize>(),
            TextSize::of(text)
        );
        GreenNode(Arc::new(GreenNodeData {
            kind,
            text_len: TextSize::of(text),
            children: Box::new([]),
            extra: Some(Box::new(NodeExtra::Lazy(GreenLazyNode {
                kind,
                text: text.into(),
                lexemes,
                parser,
                parsed: OnceLock::new(),
            }))),
        }))
    }

    fn with_extra(
        kind: RawSyntaxKind,
        children: impl IntoIterator<Item = GreenElement>,
        extra: Option<NodeExtra>,
    ) -> GreenNode {
        let mut text_len = TextSize::ZERO;
        let children: Box<[GreenChild]> = children
            .into_iter()
            .map(|element| {
                let rel_offset = text_len;
                text_len += element.text_len();
                GreenChild {
                    rel_offset,
                    element,
                }
            })
            .collect();
        GreenNode(Arc::new(GreenNodeData {
            kind,
            text_len,
            children,
            extra: extra.map(Box::new),
        }))
    }

    pub fn kind(&self) -> RawSyntaxKind {
        self.0.kind
    }

    pub fn text_len(&self) -> TextSize {
        self.0.text_len
    }

    /// The children of this node, moved out of it unless the node is shared.
    fn into_children(self) -> Box<[GreenChild]> {
        match Arc::try_unwrap(self.0) {
            Ok(data) => data.children,
            Err(shared) => GreenNode(shared).children().to_vec().into_boxed_slice(),
        }
    }

    /// The children of this node. Forces the parsing of a lazy node.
    pub fn children(&self) -> &[GreenChild] {
        match self.lazy() {
            Some(lazy) => lazy.children(),
            None => &self.0.children,
        }
    }

    pub fn lazy(&self) -> Option<&GreenLazyNode> {
        match self.0.extra.as_deref() {
            Some(NodeExtra::Lazy(lazy)) => Some(lazy),
            _ => None,
        }
    }

    /// Whether this is a lazy node whose contents have not been parsed yet.
    pub fn is_unparsed_lazy(&self) -> bool {
        self.lazy().is_some_and(|lazy| !lazy.is_parsed())
    }

    pub fn error_message(&self) -> Option<&str> {
        match self.0.extra.as_deref() {
            Some(NodeExtra::Error(message)) => Some(message),
            _ => None,
        }
    }

    pub fn text(&self) -> String {
        let mut text = String::with_capacity(u32::from(self.text_len()) as usize);
        self.write_text(&mut text);
        text
    }

    pub fn write_text(&self, buffer: &mut String) {
        if let Some(lazy) = self.lazy().filter(|lazy| !lazy.is_parsed()) {
            buffer.push_str(lazy.text());
            return;
        }
        for child in self.children() {
            match &child.element {
                GreenElement::Node(node) => node.write_text(buffer),
                GreenElement::Token(token) => buffer.push_str(token.text()),
            }
        }
    }

    /// Gives the unparsed lazy nodes of this tree the contents of the parsed lazy nodes of
    /// `old` with the same kind and text, so that a reparsed file does not parse the function
    /// bodies an edit left untouched once more. Lazy nodes are only looked for outside of
    /// other lazy nodes.
    pub fn reuse_parsed_lazy_nodes(&self, old: &GreenNode) {
        let mut parsed = FxHashMap::default();
        old.collect_parsed_lazy_nodes(&mut parsed);
        if !parsed.is_empty() {
            self.adopt_parsed_lazy_nodes(&parsed);
        }
    }

    fn collect_parsed_lazy_nodes<'a>(
        &'a self,
        parsed: &mut FxHashMap<(RawSyntaxKind, &'a str), &'a [GreenChild]>,
    ) {
        if let Some(lazy) = self.lazy() {
            if let Some(children) = lazy.parsed.get() {
                parsed.insert((lazy.kind, lazy.text()), children);
            }
            return;
        }
        for child in self.0.children.iter() {
            if let GreenElement::Node(node) = &child.element {
                node.collect_parsed_lazy_nodes(parsed);
            }
        }
    }

    fn adopt_parsed_lazy_nodes(&self, parsed: &FxHashMap<(RawSyntaxKind, &str), &[GreenChild]>) {
        if let Some(lazy) = self.lazy() {
            if let Some(children) = parsed.get(&(lazy.kind, lazy.text())) {
                let _ = lazy.parsed.set(children.to_vec().into_boxed_slice());
            }
            return;
        }
        for child in self.0.children.iter() {
            if let GreenElement::Node(node) = &child.element {
                node.adopt_parsed_lazy_nodes(parsed);
            }
        }
    }

    /// Returns a copy of this node with the child at `index` replaced by `new_child`.
    pub fn replace_child(&self, index: usize, new_child: GreenElement) -> GreenNode {
        self.splice_children(index..index + 1, [new_child])
    }

    pub fn splice_children(
        &self,
        range: std::ops::Range<usize>,
        replace_with: impl IntoIterator<Item = GreenElement>,
    ) -> GreenNode {
        let mut children: Vec<GreenElement> = self
            .children()
            .iter()
            .map(|child| child.element.clone())
            .collect();
        children.splice(range, replace_with);
        let extra = self
            .error_message()
            .map(|message| NodeExtra::Error(message.into()));
        GreenNode::with_extra(self.kind(), children, extra)
    }

    pub fn ptr_eq(&self, other: &GreenNode) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn addr(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }
}

impl PartialEq for GreenNode {
    fn eq(&self, other: &GreenNode) -> bool {
        if self.ptr_eq(other) {
            return true;
        }
        if self.kind() != other.kind()
            || self.text_len() != other.text_len()
            || self.error_message() != other.error_message()
        {
            return false;
        }
        match (self.lazy(), other.lazy()) {
            (Some(left), Some(right)) if !left.is_parsed() || !right.is_parsed() => {
                left.text() == right.text()
            }
            _ => self.children() == other.children(),
        }
    }
}

impl Eq for GreenNode {}

impl Hash for GreenNode {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.kind().hash(state);
        self.text_len().hash(state);
    }
}

impl fmt::Debug for GreenNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = f.debug_struct("GreenNode");
        debug
            .field("kind", &self.kind())
            .field("text_len", &self.text_len());
        if let Some(message) = self.error_message() {
            debug.field("error", &message);
        }
        match self.lazy().filter(|lazy| !lazy.is_parsed()) {
            Some(lazy) => debug.field("lazy", lazy),
            None => debug.field("children", &self.children()),
        };
        debug.finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum GreenElement {
    Node(GreenNode),
    Token(GreenToken),
}

impl GreenElement {
    pub fn kind(&self) -> RawSyntaxKind {
        match self {
            GreenElement::Node(node) => node.kind(),
            GreenElement::Token(token) => token.kind(),
        }
    }

    pub fn text_len(&self) -> TextSize {
        match self {
            GreenElement::Node(node) => node.text_len(),
            GreenElement::Token(token) => token.text_len(),
        }
    }

    pub fn as_node(&self) -> Option<&GreenNode> {
        match self {
            GreenElement::Node(node) => Some(node),
            GreenElement::Token(_) => None,
        }
    }

    pub fn as_token(&self) -> Option<&GreenToken> {
        match self {
            GreenElement::Node(_) => None,
            GreenElement::Token(token) => Some(token),
        }
    }

    pub fn write_text(&self, buffer: &mut String) {
        match self {
            GreenElement::Node(node) => node.write_text(buffer),
            GreenElement::Token(token) => buffer.push_str(token.text()),
        }
    }
}

impl From<GreenNode> for GreenElement {
    fn from(node: GreenNode) -> GreenElement {
        GreenElement::Node(node)
    }
}

impl From<GreenToken> for GreenElement {
    fn from(token: GreenToken) -> GreenElement {
        GreenElement::Token(token)
    }
}

/// A position in a [`GreenNodeBuilder`] at which a node can later be started retroactively.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checkpoint(usize);

/// Builds a green tree bottom-up from a stream of start/token/finish events, deduplicating
/// identical tokens.
#[derive(Default)]
pub struct GreenNodeBuilder {
    parents: Vec<(RawSyntaxKind, Option<SmolStr>, usize)>,
    children: Vec<GreenElement>,
    /// The tokens built so far by the hash of their kind and text. Tokens whose hashes collide
    /// are not deduplicated.
    tokens: FxHashMap<u64, GreenToken>,
}

impl GreenNodeBuilder {
    pub fn new() -> GreenNodeBuilder {
        GreenNodeBuilder::default()
    }

    pub fn token(&mut self, kind: RawSyntaxKind, text: &str) {
        let mut hasher = FxHasher::default();
        kind.hash(&mut hasher);
        text.hash(&mut hasher);
        let token = match self.tokens.entry(hasher.finish()) {
            Entry::Occupied(entry) if entry.get().kind() == kind && entry.get().text() == text => {
                entry.get().clone()
            }
            Entry::Occupied(_) => GreenToken::new(kind, text),
            Entry::Vacant(entry) => entry.insert(GreenToken::new(kind, text)).clone(),
        };
        self.children.push(token.into());
    }

    /// Appends an already built element, e.g. a lazy node.
    pub fn push(&mut self, element: impl Into<GreenElement>) {
        self.children.push(element.into());
    }

    pub fn start_node(&mut self, kind: RawSyntaxKind) {
        self.parents.push((kind, None, self.children.len()));
    }

    pub fn start_error_node(&mut self, kind: RawSyntaxKind, message: impl Into<SmolStr>) {
        self.parents
            .push((kind, Some(message.into()), self.children.len()));
    }

    /// Finishes the innermost started node. Does nothing if there is no such node.
    pub fn finish_node(&mut self) {
        let Some((kind, error, first_child)) = self.parents.pop() else {
            tracing::error!("finish_node called without a matching start_node");
            return;
        };
        let children = self.children.drain(first_child..);
        let node = GreenNode::with_extra(kind, children, error.map(NodeExtra::Error));
        self.children.push(node.into());
    }

    pub fn checkpoint(&self) -> Checkpoint {
        Checkpoint(self.children.len())
    }

    /// Starts a node that wraps everything pushed since `checkpoint`.
    pub fn start_node_at(&mut self, checkpoint: Checkpoint, kind: RawSyntaxKind) {
        let Checkpoint(index) = checkpoint;
        let index = match self.parents.last() {
            Some(&(_, _, first_child)) if index < first_child => {
                tracing::error!("checkpoint is older than the innermost started node");
                first_child
            }
            _ => index.min(self.children.len()),
        };
        self.parents.push((kind, None, index));
    }

    /// Returns the single root node. Unfinished nodes are closed, and several top-level
    /// elements are an error reported by returning `None`.
    pub fn finish(mut self) -> Option<GreenNode> {
        if !self.parents.is_empty() {
            tracing::error!("GreenNodeBuilder::finish called with unfinished nodes");
            while !self.parents.is_empty() {
                self.finish_node();
            }
        }
        match self.children.pop() {
            Some(GreenElement::Node(node)) if self.children.is_empty() => Some(node),
            _ => None,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub const ROOT: RawSyntaxKind = RawSyntaxKind(100);
    pub const LIST: RawSyntaxKind = RawSyntaxKind(101);
    pub const ITEM: RawSyntaxKind = RawSyntaxKind(102);
    pub const ERROR: RawSyntaxKind = RawSyntaxKind(103);
    pub const BLOCK: RawSyntaxKind = RawSyntaxKind(104);
    pub const IDENT: RawSyntaxKind = RawSyntaxKind(1);
    pub const WHITESPACE: RawSyntaxKind = RawSyntaxKind(2);
    pub const COMMA: RawSyntaxKind = RawSyntaxKind(3);
    pub const LBRACE: RawSyntaxKind = RawSyntaxKind(4);
    pub const RBRACE: RawSyntaxKind = RawSyntaxKind(5);
    pub const COMMENT: RawSyntaxKind = RawSyntaxKind(6);
    pub const NUMBER: RawSyntaxKind = RawSyntaxKind(7);

    /// `ROOT(LIST(ITEM("a") "," " " ITEM("b")) " " IDENT("c"))`
    pub fn sample_tree() -> GreenNode {
        let mut builder = GreenNodeBuilder::new();
        builder.start_node(ROOT);
        builder.start_node(LIST);
        builder.start_node(ITEM);
        builder.token(IDENT, "a");
        builder.finish_node();
        builder.token(COMMA, ",");
        builder.token(WHITESPACE, " ");
        builder.start_node(ITEM);
        builder.token(IDENT, "b");
        builder.finish_node();
        builder.finish_node();
        builder.token(WHITESPACE, " ");
        builder.token(IDENT, "c");
        builder.finish_node();
        builder.finish().expect("single root")
    }

    #[test]
    fn builder_round_trips_text() {
        let tree = sample_tree();
        assert_eq!(tree.text(), "a, b c");
        assert_eq!(tree.text_len(), TextSize::new(6));
        assert_eq!(tree.kind(), ROOT);
        let offsets: Vec<_> = tree
            .children()
            .iter()
            .map(|child| u32::from(child.rel_offset))
            .collect();
        assert_eq!(offsets, [0, 4, 5]);
    }

    #[test]
    fn identical_tokens_are_shared() {
        let tree = sample_tree();
        let list = tree.children()[0].element.as_node().unwrap();
        let space_in_list = list.children()[2].element.as_token().unwrap();
        let space_in_root = tree.children()[1].element.as_token().unwrap();
        assert!(space_in_list.ptr_eq(space_in_root));
    }

    #[test]
    fn structural_equality() {
        assert_eq!(sample_tree(), sample_tree());
        let other = sample_tree().replace_child(2, GreenToken::new(IDENT, "d").into());
        assert_ne!(sample_tree(), other);
        assert_eq!(other.text(), "a, b d");
    }

    #[test]
    fn checkpoint_wraps_previous_children() {
        let mut builder = GreenNodeBuilder::new();
        builder.start_node(ROOT);
        let checkpoint = builder.checkpoint();
        builder.token(IDENT, "a");
        builder.token(COMMA, ",");
        builder.start_node_at(checkpoint, LIST);
        builder.finish_node();
        builder.finish_node();
        let root = builder.finish().unwrap();
        assert_eq!(root.children().len(), 1);
        assert_eq!(root.children()[0].element.kind(), LIST);
        assert_eq!(root.text(), "a,");
    }

    #[test]
    fn error_nodes_keep_messages() {
        let error = GreenNode::new_error(ERROR, "',' expected", []);
        assert_eq!(error.error_message(), Some("',' expected"));
        assert_eq!(error.text_len(), TextSize::ZERO);
        assert_ne!(error, GreenNode::new(ERROR, []));
    }

    fn parse_block(lazy: &GreenLazyNode) -> Option<GreenNode> {
        let mut builder = GreenNodeBuilder::new();
        builder.start_node(lazy.kind());
        let mut offset = TextSize::ZERO;
        for &(kind, len) in lazy.lexemes() {
            let text = &lazy.text()[TextRange::at(offset, len)];
            if kind == IDENT {
                builder.start_node(ITEM);
                builder.token(kind, text);
                builder.finish_node();
            } else {
                builder.token(kind, text);
            }
            offset += len;
        }
        builder.finish_node();
        builder.finish()
    }

    fn lazy_block() -> GreenNode {
        GreenNode::new_lazy(
            BLOCK,
            "{ a }",
            [
                (LBRACE, TextSize::new(1)),
                (WHITESPACE, TextSize::new(1)),
                (IDENT, TextSize::new(1)),
                (WHITESPACE, TextSize::new(1)),
                (RBRACE, TextSize::new(1)),
            ],
            parse_block,
        )
    }

    #[test]
    fn lazy_node_parses_on_demand() {
        let block = lazy_block();
        assert!(block.is_unparsed_lazy());
        assert_eq!(block.text(), "{ a }");
        assert!(block.is_unparsed_lazy());
        assert_eq!(block.children().len(), 5);
        assert_eq!(block.children()[2].element.kind(), ITEM);
        assert!(!block.is_unparsed_lazy());
        assert_eq!(block.text(), "{ a }");
    }

    #[test]
    fn lazy_node_falls_back_to_flat_tokens() {
        let block = GreenNode::new_lazy(
            BLOCK,
            "{}",
            [(LBRACE, TextSize::new(1)), (RBRACE, TextSize::new(1))],
            |_| None,
        );
        let kinds: Vec<_> = block.children().iter().map(|c| c.element.kind()).collect();
        assert_eq!(kinds, [LBRACE, RBRACE]);
        assert_eq!(block.text(), "{}");
    }
}
