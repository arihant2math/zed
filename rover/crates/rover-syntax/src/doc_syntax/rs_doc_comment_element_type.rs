//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/doc/psi/RsDocCommentElementType.kt

use crate::doc_syntax::{
    MarkdownDocument, MarkdownNode, RsDocElementTypes, RsDocKind, RsDocLinkDestinationParser,
    RsPathParser,
};
use crate::generated::SyntaxKind::{
    self, DOC_DATA, DOC_GAP, DOC_LINK_DESTINATION, DOC_SHORT_REFERENCE_LINK, WHITE_SPACE,
};
use crate::green::{GreenElement, GreenNode, GreenToken};
use crate::parser::parse_doc_link_path;
use crate::red::{SyntaxNode, SyntaxToken};
use crate::token_type::RS_DOC_COMMENTS;
use crate::toml_syntax::TomlSyntaxKind;

/// The lazily parsed doc comment tokens (`RS_DOC_COMMENTS`): their contents are a Markdown
/// tree whose leaves are [`DOC_DATA`] (Markdown text), [`DOC_GAP`] (comment decoration) and
/// whitespace, with doc link destinations parsed as Rust paths.
pub struct RsDocCommentElementType;

impl RsDocCommentElementType {
    /// Parses the doc comment `text` of token type `kind` into a node of the same kind.
    /// `path_parser` parses the Rust paths of doc links.
    ///
    /// Returns `None` if `kind` is not a doc comment kind.
    pub fn do_parse_contents(
        kind: SyntaxKind,
        text: &str,
        path_parser: RsPathParser<'_>,
    ) -> Option<GreenNode> {
        let doc_kind = RsDocKind::of(kind)?;
        let text_map = RsDocTextMap::new(text, doc_kind);
        let markdown = MarkdownDocument::parse(&text_map.mapped_text);
        let mut builder = RsDocMarkdownAstBuilder {
            text_map: &text_map,
            markdown: &markdown,
            path_parser,
            prev_node_end: 0,
        };
        let children = builder.build_tree(&markdown.children);
        Some(GreenNode::new(kind.raw(), children))
    }

    /// The Markdown tree of the doc comment `token` in place of the token, like the lazily
    /// parsed `RsDocCommentImpl`. `None` if the token is not a doc comment of a Rust tree.
    pub fn contents(token: &SyntaxToken) -> Option<SyntaxNode> {
        let is_toml_tree = token.tree_root().green().kind() == TomlSyntaxKind::TOML_FILE.raw();
        if is_toml_tree || !RS_DOC_COMMENTS.contains(token.kind()) {
            return None;
        }
        token.lazy_contents(|green| {
            let kind = SyntaxKind::from_raw(green.kind())?;
            RsDocCommentElementType::do_parse_contents(kind, green.text(), &parse_doc_link_path)
        })
    }
}

struct RsDocMarkdownAstBuilder<'a> {
    text_map: &'a RsDocTextMap<'a>,
    markdown: &'a MarkdownDocument,
    path_parser: RsPathParser<'a>,
    prev_node_end: usize,
}

impl RsDocMarkdownAstBuilder<'_> {
    fn build_tree(&mut self, markdown_children: &[MarkdownNode]) -> Vec<GreenElement> {
        let mut root = Vec::new();
        for markdown_child in markdown_children {
            self.visit_node(&mut root, markdown_child);
        }
        let text_len = self.text_map.original_text.len();
        if self.prev_node_end < text_len {
            self.insert_leaves(&mut root, self.prev_node_end, text_len);
        }
        root
    }

    fn visit_node(&mut self, parent: &mut Vec<GreenElement>, markdown_node: &MarkdownNode) {
        let kind = RsDocElementTypes::map_markdown_to_rust(markdown_node.kind);
        self.insert_leaves_until(parent, markdown_node.start);
        let mut children = Vec::new();
        self.visit_children(kind, &mut children, markdown_node);
        self.insert_leaves_until(&mut children, markdown_node.end);
        parent.push(GreenNode::new(kind.raw(), children).into());
    }

    fn visit_children(
        &mut self,
        kind: SyntaxKind,
        node: &mut Vec<GreenElement>,
        markdown_node: &MarkdownNode,
    ) {
        if kind == DOC_LINK_DESTINATION {
            let (start, end) = self
                .text_map
                .map_range(markdown_node.start, markdown_node.end);
            if let Some(mapped_text) = self.text_map.map_fully(start, end) {
                node.extend(RsDocLinkDestinationParser::parse(
                    mapped_text,
                    self.path_parser,
                ));
                self.prev_node_end = end;
                return;
            }
        }
        if kind == DOC_SHORT_REFERENCE_LINK
            && self.try_parse_short_doc_link_as_rs_path(node, markdown_node)
        {
            return;
        }
        for markdown_child in &markdown_node.children {
            self.visit_node(node, markdown_child);
        }
    }

    /// ```text
    /// /// [bar1] - direct link, refers to `bar1`, parsed as RsPath
    /// /// [bar2] - label, refers to `bar3`
    /// ///
    /// /// [bar2]: bar3
    /// pub fn foo() {}
    /// ```
    fn try_parse_short_doc_link_as_rs_path(
        &mut self,
        node: &mut Vec<GreenElement>,
        markdown_node: &MarkdownNode,
    ) -> bool {
        let (start, end) = self
            .text_map
            .map_range(markdown_node.start, markdown_node.end);
        let Some(mapped_text) = self.text_map.map_fully(start, end) else {
            return false;
        };
        if !mapped_text.starts_with('[') || !mapped_text.ends_with(']') {
            return false;
        }
        if self.markdown.has_link_definition(mapped_text) {
            return false;
        }
        let Some(link_node) =
            RsDocLinkDestinationParser::parse_short_link(mapped_text, self.path_parser)
        else {
            return false;
        };
        node.extend(link_node);
        self.prev_node_end = end;
        true
    }

    fn insert_leaves(&self, node: &mut Vec<GreenElement>, start_offset: usize, end_offset: usize) {
        self.text_map
            .process_pieces_in_range(start_offset, end_offset, |piece, text| {
                let kind = match piece {
                    PieceKind::Text => DOC_DATA,
                    PieceKind::Gap => DOC_GAP,
                    PieceKind::Whitespace => WHITE_SPACE,
                };
                node.push(GreenToken::new(kind.raw(), text).into());
            });
    }

    fn insert_leaves_until(&mut self, node: &mut Vec<GreenElement>, markdown_end_offset: usize) {
        let end_offset = self
            .text_map
            .map_offset_from_markdown_to_rust(markdown_end_offset);
        if end_offset > self.prev_node_end {
            self.insert_leaves(node, self.prev_node_end, end_offset);
            self.prev_node_end = end_offset;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PieceKind {
    Text,
    Gap,
    Whitespace,
}

/// A part of the original doc comment text.
#[derive(Debug, Clone, Copy)]
struct Piece {
    start: usize,
    end: usize,
    kind: PieceKind,
}

/// The doc comment text without decoration (the Markdown text), and the mapping between it
/// and the original text.
struct RsDocTextMap<'a> {
    original_text: &'a str,
    mapped_text: String,
    /// `mapped_text` offset -> `original_text` offset.
    offset_map: Vec<usize>,
    /// The pieces covering `original_text`, in order.
    pieces: Vec<Piece>,
}

impl<'a> RsDocTextMap<'a> {
    fn new(text: &'a str, kind: RsDocKind) -> RsDocTextMap<'a> {
        let mut pieces: Vec<Piece> = Vec::new();
        let mut mapped_text = String::new();
        let mut map = vec![0; text.len() + 1];
        for line in kind.remove_decoration_to_lines(text) {
            if line.has_prefix() {
                merge_or_add_gap_with_ws(
                    &mut pieces,
                    text,
                    line.start_offset(),
                    line.content_start_offset(),
                );
            }
            if line.has_content() {
                let content_start = line.content_start_offset();
                let content = line.content();
                for i in 0..content.len() {
                    map[mapped_text.len() + i] = content_start + i;
                }
                map[mapped_text.len() + content.len()] = content_start + content.len();
                mapped_text.push_str(content);
                pieces.push(Piece {
                    start: content_start,
                    end: line.content_end_offset(),
                    kind: PieceKind::Text,
                });
            }
            if line.has_suffix() {
                merge_or_add_gap_with_ws(
                    &mut pieces,
                    text,
                    line.content_end_offset(),
                    line.end_offset(),
                );
            }
            if !line.is_last_line {
                let line_break = line.end_offset();
                if !line.is_removed {
                    map[mapped_text.len()] = line_break;
                    map[mapped_text.len() + 1] = line_break + 1;
                    mapped_text.push('\n');
                }
                merge_or_add_ws(&mut pieces, line_break, line_break + 1);
            }
        }
        debug_assert!(mapped_text.len() <= text.len());
        debug_assert!((0..mapped_text.len()).all(|i| map[i + 1] > map[i]));
        RsDocTextMap {
            original_text: text,
            mapped_text,
            offset_map: map,
            pieces,
        }
    }

    fn map_offset_from_markdown_to_rust(&self, offset: usize) -> usize {
        self.offset_map[offset]
    }

    fn map_range(&self, start: usize, end: usize) -> (usize, usize) {
        (
            self.map_offset_from_markdown_to_rust(start),
            self.map_offset_from_markdown_to_rust(end),
        )
    }

    fn process_pieces_in_range(
        &self,
        start_offset: usize,
        end_offset: usize,
        mut processor: impl FnMut(PieceKind, &'a str),
    ) {
        for piece in &self.pieces {
            if start_offset < piece.end && end_offset > piece.start {
                let start = piece.start.max(start_offset);
                let end = piece.end.min(end_offset);
                if start < end {
                    processor(piece.kind, &self.original_text[start..end]);
                }
            }
        }
    }

    /// The text of the range if it is a single piece of Markdown text.
    fn map_fully(&self, start: usize, end: usize) -> Option<&'a str> {
        let piece = self
            .pieces
            .iter()
            .find(|piece| start < piece.end && end > piece.start)?;
        let cut_start = piece.start.max(start);
        let cut_end = piece.end.min(end);
        (piece.kind == PieceKind::Text && cut_end - cut_start == end - start)
            .then(|| &self.original_text[cut_start..cut_end])
    }
}

const WHITESPACE_CHARS: &[char] = &['\n', '\t', ' '];

fn merge_or_add_gap_with_ws(pieces: &mut Vec<Piece>, text: &str, start: usize, end: usize) {
    let str = &text[start..end];
    let gap_start = start + (str.len() - str.trim_start_matches(WHITESPACE_CHARS).len());
    if gap_start != start {
        merge_or_add_ws(pieces, start, gap_start);
    }
    if gap_start != end {
        let gap_end = gap_start
            + text[gap_start..end]
                .trim_end_matches(WHITESPACE_CHARS)
                .len();
        pieces.push(Piece {
            start: gap_start,
            end: gap_end,
            kind: PieceKind::Gap,
        });
        if gap_end != end {
            merge_or_add_ws(pieces, gap_end, end);
        }
    }
}

fn merge_or_add_ws(pieces: &mut Vec<Piece>, start: usize, end: usize) {
    match pieces.last_mut() {
        Some(last) if last.kind == PieceKind::Whitespace && last.end == start => last.end = end,
        _ => pieces.push(Piece {
            start,
            end,
            kind: PieceKind::Whitespace,
        }),
    }
}
