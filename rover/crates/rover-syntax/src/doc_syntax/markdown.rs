//! A CommonMark parser producing the parts of an intellij-markdown syntax tree that RustDoc
//! comment trees are built from.
//!
//! Only the element types [`MarkdownElementType`] has variants for are produced; paragraphs,
//! lists and block quotes are parsed but not materialized since the doc comment tree builder
//! skips them anyway. Deviations from CommonMark follow intellij-markdown: reference links are
//! recognized whether or not their label is defined, and inline link destinations may contain
//! spaces when no title follows them.

use rustc_hash::FxHashSet;

use crate::doc_syntax::MarkdownElementType;

/// A node of the Markdown tree; offsets are byte offsets into the parsed text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkdownNode {
    pub kind: MarkdownElementType,
    pub start: usize,
    pub end: usize,
    pub children: Vec<MarkdownNode>,
}

/// A parsed Markdown document: its top-level nodes and the labels of its link definitions.
#[derive(Debug, Clone, Default)]
pub struct MarkdownDocument {
    pub children: Vec<MarkdownNode>,
    link_labels: FxHashSet<String>,
}

impl MarkdownDocument {
    pub fn parse(text: &str) -> MarkdownDocument {
        let mut parser = BlockParser {
            text,
            containers: Vec::new(),
            leaf: None,
            nodes: Vec::new(),
            link_labels: FxHashSet::default(),
        };
        let mut line_start = 0;
        loop {
            let line_end = text[line_start..]
                .find('\n')
                .map_or(text.len(), |i| line_start + i);
            parser.process_line(line_start, line_end);
            if line_end == text.len() {
                break;
            }
            line_start = line_end + 1;
        }
        parser.close_leaf();
        MarkdownDocument {
            children: parser.nodes,
            link_labels: parser.link_labels,
        }
    }

    /// Whether a link definition with `label` (including the brackets) exists, intellij-markdown's
    /// `LinkMap.getLinkInfo(label) != null`.
    pub fn has_link_definition(&self, label: &str) -> bool {
        self.link_labels.contains(&normalize_label(label))
    }
}

fn normalize_label(label: &str) -> String {
    label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[derive(Debug, Clone, Copy)]
enum Container {
    BlockQuote,
    ListItem { content_indent: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HtmlEnd {
    Contains(&'static str),
    ContainsAnyCase(&'static str),
    BlankLine,
}

#[derive(Debug)]
enum Leaf {
    Paragraph {
        segments: Vec<(usize, usize)>,
    },
    Fence {
        fence_char: u8,
        fence_len: usize,
        start: usize,
        marker: (usize, usize),
        lang: Option<(usize, usize)>,
        close: Option<(usize, usize)>,
        end: usize,
    },
    IndentedCode {
        start: usize,
        end: usize,
    },
    Html {
        start: usize,
        end: usize,
        until: HtmlEnd,
    },
}

/// The unconsumed rest of the current line.
#[derive(Debug, Clone, Copy)]
struct Line {
    pos: usize,
    end: usize,
}

struct BlockParser<'t> {
    text: &'t str,
    containers: Vec<Container>,
    leaf: Option<Leaf>,
    nodes: Vec<MarkdownNode>,
    link_labels: FxHashSet<String>,
}

fn is_blank(text: &str) -> bool {
    text.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\r'))
}

fn trim_end_offset(text: &str, start: usize, end: usize) -> usize {
    start + text[start..end].trim_end_matches([' ', '\t', '\r']).len()
}

impl<'t> BlockParser<'t> {
    /// Columns and bytes of the indentation at `pos`.
    fn indent(&self, line: Line) -> (usize, usize) {
        let mut cols = 0;
        let mut bytes = 0;
        for b in self.text[line.pos..line.end].bytes() {
            match b {
                b' ' => cols += 1,
                b'\t' => cols += 4 - cols % 4,
                _ => break,
            }
            bytes += 1;
        }
        (cols, bytes)
    }

    fn advance_cols(&self, line: &mut Line, cols: usize) {
        let mut consumed = 0;
        while consumed < cols && line.pos < line.end {
            match self.text.as_bytes()[line.pos] {
                b' ' => consumed += 1,
                b'\t' => consumed += 4 - consumed % 4,
                _ => break,
            }
            line.pos += 1;
        }
    }

    fn rest(&self, line: Line) -> &'t str {
        &self.text[line.pos..line.end]
    }

    fn process_line(&mut self, line_start: usize, line_end: usize) {
        let text = self.text;
        let end = if text[line_start..line_end].ends_with('\r') {
            line_end - 1
        } else {
            line_end
        };
        let mut line = Line {
            pos: line_start,
            end,
        };

        let mut matched = 0;
        while matched < self.containers.len() {
            match self.containers[matched] {
                Container::BlockQuote => {
                    let (cols, bytes) = self.indent(line);
                    if cols > 3 || text.as_bytes().get(line.pos + bytes) != Some(&b'>') {
                        break;
                    }
                    line.pos += bytes + 1;
                    if matches!(text.as_bytes().get(line.pos), Some(b' ' | b'\t'))
                        && line.pos < line.end
                    {
                        line.pos += 1;
                    }
                }
                Container::ListItem { content_indent } => {
                    if is_blank(self.rest(line)) {
                        line.pos = line.end;
                    } else {
                        let (cols, _) = self.indent(line);
                        if cols < content_indent {
                            break;
                        }
                        self.advance_cols(&mut line, content_indent);
                    }
                }
            }
            matched += 1;
        }
        let all_matched = matched == self.containers.len();

        if all_matched {
            let (cols, bytes) = self.indent(line);
            let line_rest = self.rest(line);
            match &mut self.leaf {
                Some(Leaf::Fence {
                    fence_char,
                    fence_len,
                    close,
                    end: fence_end,
                    ..
                }) => {
                    let rest = &line_rest[bytes..];
                    let run = rest.bytes().take_while(|b| *b == *fence_char).count();
                    if cols <= 3 && run >= *fence_len && is_blank(&rest[run..]) {
                        let marker_start = line.pos + bytes;
                        *close = Some((marker_start, marker_start + run));
                        *fence_end = marker_start + run;
                        self.close_leaf();
                    } else {
                        *fence_end = line.end;
                    }
                    return;
                }
                Some(Leaf::Html {
                    until,
                    end: html_end,
                    ..
                }) => {
                    let until = *until;
                    if until == HtmlEnd::BlankLine && is_blank(line_rest) {
                        self.close_leaf();
                        return;
                    }
                    *html_end = line.end;
                    if html_end_matches(until, line_rest) {
                        self.close_leaf();
                    }
                    return;
                }
                _ => {}
            }
        }

        let mut started_container = false;
        loop {
            let (cols, bytes) = self.indent(line);
            let q = line.pos + bytes;
            let rest = &text[q..line.end];
            let paragraph_continues =
                matches!(self.leaf, Some(Leaf::Paragraph { .. })) && !started_container;
            if cols >= 4 {
                if paragraph_continues || is_blank(rest) {
                    break;
                }
                if all_matched
                    && !started_container
                    && let Some(Leaf::IndentedCode { end: code_end, .. }) = &mut self.leaf
                {
                    *code_end = line.end;
                    return;
                }
                self.close_unmatched(matched);
                self.close_leaf();
                self.leaf = Some(Leaf::IndentedCode {
                    start: line.pos,
                    end: line.end,
                });
                return;
            }
            let interrupts_paragraph = paragraph_continues && all_matched;
            match rest.as_bytes().first() {
                Some(b'>') => {
                    self.close_unmatched(matched);
                    self.close_leaf();
                    line.pos = q + 1;
                    if matches!(text.as_bytes().get(line.pos), Some(b' ' | b'\t'))
                        && line.pos < line.end
                    {
                        line.pos += 1;
                    }
                    self.containers.push(Container::BlockQuote);
                    matched = self.containers.len();
                    started_container = true;
                    continue;
                }
                Some(b'#') => {
                    if let Some(content) = atx_content(rest) {
                        self.close_unmatched(matched);
                        self.close_leaf();
                        let children = content
                            .map(|(s, e)| {
                                let segments = [(q + s, q + e)];
                                parse_inline_segments(text, &segments)
                            })
                            .unwrap_or_default();
                        self.nodes.push(MarkdownNode {
                            kind: MarkdownElementType::AtxHeading,
                            start: line.pos,
                            end: line.end,
                            children,
                        });
                        return;
                    }
                }
                Some(&c @ (b'`' | b'~')) => {
                    let run = rest.bytes().take_while(|&b| b == c).count();
                    let info = &rest[run..];
                    if run >= 3 && !(c == b'`' && info.contains('`')) {
                        self.close_unmatched(matched);
                        self.close_leaf();
                        let info_start = q + run + (info.len() - info.trim_start().len());
                        let info_end = trim_end_offset(text, info_start, line.end);
                        self.leaf = Some(Leaf::Fence {
                            fence_char: c,
                            fence_len: run,
                            start: line.pos,
                            marker: (q, q + run),
                            lang: (info_end > info_start).then_some((info_start, info_end)),
                            close: None,
                            end: line.end,
                        });
                        return;
                    }
                }
                Some(b'<') => {
                    if let Some(until) = html_block_start(rest, interrupts_paragraph) {
                        self.close_unmatched(matched);
                        self.close_leaf();
                        self.leaf = Some(Leaf::Html {
                            start: line.pos,
                            end: line.end,
                            until,
                        });
                        if html_end_matches(until, rest) {
                            self.close_leaf();
                        }
                        return;
                    }
                }
                _ => {}
            }
            if interrupts_paragraph && is_setext_underline(rest) && self.try_setext(line.end) {
                return;
            }
            if is_thematic_break(rest) {
                self.close_unmatched(matched);
                self.close_leaf();
                return;
            }
            if let Some((marker_len, padding)) = list_item_start(rest, interrupts_paragraph) {
                self.close_unmatched(matched);
                self.close_leaf();
                self.containers.push(Container::ListItem {
                    content_indent: cols + marker_len + padding,
                });
                matched = self.containers.len();
                started_container = true;
                line.pos = (q + marker_len + padding).min(line.end);
                continue;
            }
            break;
        }

        let (_, bytes) = self.indent(line);
        let content_start = line.pos + bytes;
        if is_blank(self.rest(line)) {
            if !started_container {
                self.close_unmatched(matched);
            }
            if matches!(self.leaf, Some(Leaf::Paragraph { .. })) {
                self.close_leaf();
            }
            return;
        }
        if !started_container && let Some(Leaf::Paragraph { segments }) = &mut self.leaf {
            segments.push((content_start, line.end));
            return;
        }
        self.close_unmatched(matched);
        self.close_leaf();
        self.leaf = Some(Leaf::Paragraph {
            segments: vec![(content_start, line.end)],
        });
    }

    fn close_unmatched(&mut self, matched: usize) {
        if matched < self.containers.len() {
            self.close_leaf();
            self.containers.truncate(matched);
        }
    }

    /// Turns the open paragraph into a setext heading underlined by the current line.
    fn try_setext(&mut self, underline_end: usize) -> bool {
        let Some(Leaf::Paragraph { segments }) = &self.leaf else {
            return false;
        };
        let content = Content::new(self.text, segments);
        let (definitions, rest) = parse_link_definitions(&content, &mut self.link_labels);
        if rest >= content.text.len() || is_blank(&content.text[rest..]) {
            return false;
        }
        let start = content.map_start(rest);
        let mut children = parse_inline(&content, rest);
        content.map_nodes(&mut children);
        self.nodes.extend(definitions);
        self.nodes.push(MarkdownNode {
            kind: MarkdownElementType::SetextHeading,
            start,
            end: trim_end_offset(self.text, start, underline_end),
            children,
        });
        self.leaf = None;
        true
    }

    fn close_leaf(&mut self) {
        let Some(leaf) = self.leaf.take() else {
            return;
        };
        match leaf {
            Leaf::Paragraph { segments } => {
                let content = Content::new(self.text, &segments);
                let (definitions, rest) = parse_link_definitions(&content, &mut self.link_labels);
                self.nodes.extend(definitions);
                let mut children = parse_inline(&content, rest);
                content.map_nodes(&mut children);
                self.nodes.extend(children);
            }
            Leaf::Fence {
                start,
                marker,
                lang,
                close,
                end,
                ..
            } => {
                let mut children = vec![leaf_node(MarkdownElementType::CodeFenceStart, marker)];
                if let Some(lang) = lang {
                    children.push(leaf_node(MarkdownElementType::FenceLang, lang));
                }
                if let Some(close) = close {
                    children.push(leaf_node(MarkdownElementType::CodeFenceEnd, close));
                }
                self.nodes.push(MarkdownNode {
                    kind: MarkdownElementType::CodeFence,
                    start,
                    end,
                    children,
                });
            }
            Leaf::IndentedCode { start, end } => {
                self.nodes
                    .push(leaf_node(MarkdownElementType::CodeBlock, (start, end)));
            }
            Leaf::Html { start, end, .. } => {
                self.nodes
                    .push(leaf_node(MarkdownElementType::HtmlBlock, (start, end)));
            }
        }
    }
}

fn leaf_node(kind: MarkdownElementType, (start, end): (usize, usize)) -> MarkdownNode {
    MarkdownNode {
        kind,
        start,
        end,
        children: Vec::new(),
    }
}

/// The range of the inline content of an ATX heading line (relative to `line`), `Some(None)`
/// for an empty heading, `None` if the line is not an ATX heading.
fn atx_content(line: &str) -> Option<Option<(usize, usize)>> {
    let level = line.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let after = &line[level..];
    if !(after.is_empty() || after.starts_with([' ', '\t'])) {
        return None;
    }
    let start = level + (after.len() - after.trim_start_matches([' ', '\t']).len());
    let mut end = start + line[start..].trim_end_matches([' ', '\t', '\r']).len();
    let content = &line[start..end];
    let without_closing = content.trim_end_matches('#');
    if without_closing.is_empty() {
        end = start;
    } else if without_closing.ends_with([' ', '\t']) {
        end = start + without_closing.trim_end_matches([' ', '\t']).len();
    }
    Some((end > start).then_some((start, end)))
}

fn is_setext_underline(line: &str) -> bool {
    let trimmed = line.trim_end_matches([' ', '\t', '\r']);
    !trimmed.is_empty()
        && (trimmed.bytes().all(|b| b == b'=') || trimmed.bytes().all(|b| b == b'-'))
}

fn is_thematic_break(line: &str) -> bool {
    let Some(c) = line
        .bytes()
        .next()
        .filter(|b| matches!(b, b'*' | b'-' | b'_'))
    else {
        return false;
    };
    line.bytes()
        .all(|b| b == c || matches!(b, b' ' | b'\t' | b'\r'))
        && line.bytes().filter(|&b| b == c).count() >= 3
}

/// The marker length and content padding of a list item starting `line`.
fn list_item_start(line: &str, interrupts_paragraph: bool) -> Option<(usize, usize)> {
    let bytes = line.as_bytes();
    let marker_len = match bytes.first()? {
        b'-' | b'+' | b'*' => 1,
        b'0'..=b'9' => {
            let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
            if digits > 9 || !matches!(bytes.get(digits), Some(b'.' | b')')) {
                return None;
            }
            if interrupts_paragraph && &line[..digits] != "1" {
                return None;
            }
            digits + 1
        }
        _ => return None,
    };
    let after = &line[marker_len..];
    if !(after.is_empty() || after.starts_with([' ', '\t'])) {
        return None;
    }
    if is_blank(after) {
        if interrupts_paragraph {
            return None;
        }
        return Some((marker_len, 1));
    }
    let spaces = after
        .bytes()
        .take_while(|&b| b == b' ' || b == b'\t')
        .count();
    Some((marker_len, if spaces >= 5 { 1 } else { spaces }))
}

const HTML_BLOCK_TAGS: &[&str] = &[
    "address",
    "article",
    "aside",
    "base",
    "basefont",
    "blockquote",
    "body",
    "caption",
    "center",
    "col",
    "colgroup",
    "dd",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frame",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hr",
    "html",
    "iframe",
    "legend",
    "li",
    "link",
    "main",
    "menu",
    "menuitem",
    "nav",
    "noframes",
    "ol",
    "optgroup",
    "option",
    "p",
    "param",
    "search",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "track",
    "ul",
];

fn html_block_start(line: &str, interrupts_paragraph: bool) -> Option<HtmlEnd> {
    let lower = line.to_ascii_lowercase();
    for (tag, end) in [
        ("<script", "</script>"),
        ("<pre", "</pre>"),
        ("<style", "</style>"),
        ("<textarea", "</textarea>"),
    ] {
        if lower.starts_with(tag)
            && matches!(
                lower.as_bytes().get(tag.len()),
                None | Some(b' ' | b'\t' | b'>' | b'\r')
            )
        {
            return Some(HtmlEnd::ContainsAnyCase(end));
        }
    }
    if line.starts_with("<!--") {
        return Some(HtmlEnd::Contains("-->"));
    }
    if line.starts_with("<?") {
        return Some(HtmlEnd::Contains("?>"));
    }
    if line.starts_with("<![CDATA[") {
        return Some(HtmlEnd::Contains("]]>"));
    }
    if line.starts_with("<!") && line.as_bytes().get(2).is_some_and(u8::is_ascii_alphabetic) {
        return Some(HtmlEnd::Contains(">"));
    }
    let name_start = if lower.starts_with("</") { 2 } else { 1 };
    let name_len = lower[name_start..]
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-')
        .count();
    let name = &lower[name_start..name_start + name_len];
    let after = &lower[name_start + name_len..];
    if HTML_BLOCK_TAGS.contains(&name)
        && (after.is_empty()
            || after.starts_with([' ', '\t', '>', '\r'])
            || after.starts_with("/>"))
    {
        return Some(HtmlEnd::BlankLine);
    }
    if !interrupts_paragraph && let Some(end) = html_tag_end(line, 0) {
        let tag = &line[..end];
        let is_complete_tag = !tag.starts_with("<!") && !tag.starts_with("<?");
        if is_complete_tag && is_blank(&line[end..]) {
            return Some(HtmlEnd::BlankLine);
        }
    }
    None
}

fn html_end_matches(until: HtmlEnd, line: &str) -> bool {
    match until {
        HtmlEnd::Contains(end) => line.contains(end),
        HtmlEnd::ContainsAnyCase(end) => line.to_ascii_lowercase().contains(end),
        HtmlEnd::BlankLine => false,
    }
}

/// The end of the raw HTML (tag, comment, processing instruction, declaration or CDATA) at
/// `pos`, which must point at a `<`.
fn html_tag_end(s: &str, pos: usize) -> Option<usize> {
    let rest = &s[pos..];
    let find_after = |prefix: &str, terminator: &str| {
        rest.strip_prefix(prefix)?
            .find(terminator)
            .map(|i| pos + prefix.len() + i + terminator.len())
    };
    if rest.starts_with("<!--") {
        return find_after("<!--", "-->");
    }
    if rest.starts_with("<?") {
        return find_after("<?", "?>");
    }
    if rest.starts_with("<![CDATA[") {
        return find_after("<![CDATA[", "]]>");
    }
    if rest.starts_with("<!") {
        if !rest.as_bytes().get(2)?.is_ascii_alphabetic() {
            return None;
        }
        return rest.find('>').map(|i| pos + i + 1);
    }
    let bytes = s.as_bytes();
    let mut i = pos + 1;
    let closing = bytes.get(i) == Some(&b'/');
    if closing {
        i += 1;
    }
    if !bytes.get(i)?.is_ascii_alphabetic() {
        return None;
    }
    while bytes
        .get(i)
        .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'-')
    {
        i += 1;
    }
    let skip_ws = |mut i: usize| {
        while bytes.get(i).is_some_and(|b| b.is_ascii_whitespace()) {
            i += 1;
        }
        i
    };
    if closing {
        i = skip_ws(i);
        return (bytes.get(i) == Some(&b'>')).then_some(i + 1);
    }
    loop {
        let after_ws = skip_ws(i);
        match bytes.get(after_ws)? {
            b'>' => return Some(after_ws + 1),
            b'/' => return (bytes.get(after_ws + 1) == Some(&b'>')).then_some(after_ws + 2),
            b if after_ws > i && (b.is_ascii_alphabetic() || matches!(b, b'_' | b':')) => {
                i = after_ws;
                while bytes.get(i).is_some_and(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-')
                }) {
                    i += 1;
                }
                let value_start = skip_ws(i);
                if bytes.get(value_start) == Some(&b'=') {
                    let value = skip_ws(value_start + 1);
                    match bytes.get(value)? {
                        &quote @ (b'"' | b'\'') => {
                            let close = s[value + 1..].find(quote as char)?;
                            i = value + 1 + close + 1;
                        }
                        _ => {
                            let len = s[value..]
                                .bytes()
                                .take_while(|b| !b.is_ascii_whitespace() && !b"\"'=<>`".contains(b))
                                .count();
                            if len == 0 {
                                return None;
                            }
                            i = value + len;
                        }
                    }
                }
            }
            _ => return None,
        }
    }
}

/// The inline content of a paragraph or heading: its line segments joined with newlines.
struct Content {
    text: String,
    /// The offset in the parsed text of every byte of `text`.
    map: Vec<usize>,
}

impl Content {
    fn new(source: &str, segments: &[(usize, usize)]) -> Content {
        let mut text = String::new();
        let mut map = Vec::new();
        for (index, &(start, end)) in segments.iter().enumerate() {
            if index > 0 {
                text.push('\n');
                map.push(segments[index - 1].1);
            }
            text.push_str(&source[start..end]);
            map.extend(start..end);
        }
        Content { text, map }
    }

    fn map_start(&self, offset: usize) -> usize {
        self.map
            .get(offset)
            .copied()
            .unwrap_or_else(|| self.map_end(offset))
    }

    fn map_end(&self, offset: usize) -> usize {
        if offset == 0 {
            self.map.first().copied().unwrap_or(0)
        } else {
            self.map[offset - 1] + 1
        }
    }

    fn map_nodes(&self, nodes: &mut [MarkdownNode]) {
        for node in nodes {
            node.start = self.map_start(node.start);
            node.end = self.map_end(node.end);
            self.map_nodes(&mut node.children);
        }
    }
}

fn parse_inline_segments(source: &str, segments: &[(usize, usize)]) -> Vec<MarkdownNode> {
    let content = Content::new(source, segments);
    let mut nodes = parse_inline(&content, 0);
    content.map_nodes(&mut nodes);
    nodes
}

/// Parses the link reference definitions at the start of a paragraph. Returns them (already
/// mapped to source offsets) and the content offset after them.
fn parse_link_definitions(
    content: &Content,
    link_labels: &mut FxHashSet<String>,
) -> (Vec<MarkdownNode>, usize) {
    let s = content.text.as_str();
    let bytes = s.as_bytes();
    let mut definitions = Vec::new();
    let mut pos = 0;
    while let Some(definition) = parse_link_definition(s, pos) {
        let (node, line_end) = definition;
        link_labels.insert(normalize_label(
            &s[node.children[0].start..node.children[0].end],
        ));
        let mut node = node;
        content.map_nodes(std::slice::from_mut(&mut node));
        definitions.push(node);
        pos = if line_end < bytes.len() {
            line_end + 1
        } else {
            line_end
        };
    }
    (definitions, pos)
}

fn skip_line_ws(s: &str, mut pos: usize) -> usize {
    while matches!(s.as_bytes().get(pos), Some(b' ' | b'\t')) {
        pos += 1;
    }
    pos
}

/// Skips spaces and tabs and at most one line break.
fn skip_ws_and_line_break(s: &str, pos: usize) -> usize {
    let pos = skip_line_ws(s, pos);
    if s.as_bytes().get(pos) == Some(&b'\n') {
        skip_line_ws(s, pos + 1)
    } else {
        pos
    }
}

fn line_end_from(s: &str, pos: usize) -> usize {
    s[pos..].find('\n').map_or(s.len(), |i| pos + i)
}

fn parse_link_definition(s: &str, pos: usize) -> Option<(MarkdownNode, usize)> {
    let bytes = s.as_bytes();
    let label_end = link_label_end(s, pos, &[])?;
    if bytes.get(label_end) != Some(&b':') {
        return None;
    }
    let dest_start = skip_ws_and_line_break(s, label_end + 1);
    let dest_end = link_destination_end(s, dest_start, false)?;
    if dest_end == dest_start {
        return None;
    }
    let mut children = vec![
        leaf_node(MarkdownElementType::LinkLabel, (pos, label_end)),
        leaf_node(MarkdownElementType::LinkDestination, (dest_start, dest_end)),
    ];
    let dest_line_end = line_end_from(s, dest_end);
    let title_start = skip_ws_and_line_break(s, dest_end);
    let title = link_title_end(s, title_start)
        .filter(|_| title_start > dest_end)
        .map(|title_end| (title_end, line_end_from(s, title_end)))
        .filter(|&(title_end, title_line_end)| is_blank(&s[title_end..title_line_end]));
    let (end, line_end) = match title {
        Some((title_end, title_line_end)) => {
            children.push(leaf_node(
                MarkdownElementType::LinkTitle,
                (title_start, title_end),
            ));
            (title_end, title_line_end)
        }
        None if is_blank(&s[dest_end..dest_line_end]) => (dest_end, dest_line_end),
        None => return None,
    };
    Some((
        MarkdownNode {
            kind: MarkdownElementType::LinkDefinition,
            start: pos,
            end,
            children,
        },
        line_end,
    ))
}

/// The end (after `]`) of a link label starting at `pos`: no unescaped brackets and at least
/// one non-whitespace char. `atoms` are skipped as a whole.
fn link_label_end(s: &str, pos: usize, atoms: &[(usize, usize)]) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.get(pos) != Some(&b'[') {
        return None;
    }
    let mut i = pos + 1;
    let mut has_content = false;
    while i < bytes.len() {
        if let Some(&(_, atom_end)) = atoms.iter().find(|&&(start, _)| start == i) {
            has_content = true;
            i = atom_end;
            continue;
        }
        match bytes[i] {
            b'\\' if bytes.get(i + 1).is_some_and(u8::is_ascii_punctuation) => {
                has_content = true;
                i += 2;
            }
            b'[' => return None,
            b']' => return (has_content && i - pos <= 1000).then_some(i + 1),
            b => {
                has_content |= !b.is_ascii_whitespace();
                i += 1;
            }
        }
    }
    None
}

/// The end (after `]`) of a link text starting at `pos`: brackets must be balanced.
fn link_text_end(s: &str, pos: usize, atoms: &[(usize, usize)]) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.get(pos) != Some(&b'[') {
        return None;
    }
    let mut depth = 0;
    let mut i = pos;
    while i < bytes.len() {
        if let Some(&(_, atom_end)) = atoms.iter().find(|&&(start, _)| start == i) {
            i = atom_end;
            continue;
        }
        match bytes[i] {
            b'\\' if bytes.get(i + 1).is_some_and(u8::is_ascii_punctuation) => i += 1,
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The end of a link destination at `pos` (possibly empty). `lenient` destinations (of inline
/// links) may contain spaces not followed by a title.
fn link_destination_end(s: &str, pos: usize, lenient: bool) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.get(pos) == Some(&b'<') {
        let mut i = pos + 1;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' if bytes.get(i + 1).is_some_and(u8::is_ascii_punctuation) => i += 1,
                b'>' => return Some(i + 1),
                b'<' | b'\n' => return None,
                _ => {}
            }
            i += 1;
        }
        return None;
    }
    let mut depth = 0usize;
    let mut i = pos;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if bytes.get(i + 1).is_some_and(u8::is_ascii_punctuation) => i += 1,
            b'(' => depth += 1,
            b')' if depth == 0 => break,
            b')' => depth -= 1,
            b' ' | b'\t' | b'\n' => {
                let next = skip_line_ws(s, i);
                if !lenient
                    || bytes[i] == b'\n'
                    || matches!(
                        bytes.get(next),
                        None | Some(b'"' | b'\'' | b'(' | b')' | b'\n')
                    )
                {
                    break;
                }
            }
            b if b.is_ascii_control() => break,
            _ => {}
        }
        i += 1;
    }
    (depth == 0).then_some(i)
}

/// The end of a link title (`"..."`, `'...'` or `(...)`) at `pos`.
fn link_title_end(s: &str, pos: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let close = match bytes.get(pos)? {
        b'"' => b'"',
        b'\'' => b'\'',
        b'(' => b')',
        _ => return None,
    };
    let mut i = pos + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if bytes.get(i + 1).is_some_and(u8::is_ascii_punctuation) => i += 1,
            b if b == close => return Some(i + 1),
            b'(' if close == b')' => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

fn autolink_end(s: &str, pos: usize) -> Option<usize> {
    let rest = &s[pos + 1..];
    let end = rest.find('>')?;
    let body = &rest[..end];
    if body.is_empty()
        || body
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b == b'<' || b.is_ascii_control())
    {
        return None;
    }
    let is_uri = body.split_once(':').is_some_and(|(scheme, _)| {
        (2..=32).contains(&scheme.len())
            && scheme.as_bytes()[0].is_ascii_alphabetic()
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
    });
    let is_email = body.split_once('@').is_some_and(|(local, domain)| {
        !local.is_empty()
            && local
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(&b))
            && !domain.is_empty()
            && domain.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    && !label.starts_with('-')
                    && !label.ends_with('-')
            })
    });
    (is_uri || is_email).then_some(pos + 1 + end + 1)
}

/// Inline parsing of `content.text[start..]`; offsets of the result are content offsets.
fn parse_inline(content: &Content, start: usize) -> Vec<MarkdownNode> {
    let s = content.text.as_str();
    let bytes = s.as_bytes();
    let mut escaped = vec![false; bytes.len()];
    let mut atoms: Vec<(usize, usize)> = Vec::new();
    let mut nodes: Vec<MarkdownNode> = Vec::new();

    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if bytes.get(i + 1).is_some_and(u8::is_ascii_punctuation) => {
                escaped[i + 1] = true;
                i += 2;
            }
            b'`' => {
                let run = bytes[i..].iter().take_while(|&&b| b == b'`').count();
                let mut j = i + run;
                let mut close = None;
                while j < bytes.len() {
                    if bytes[j] == b'`' {
                        let closing_run = bytes[j..].iter().take_while(|&&b| b == b'`').count();
                        if closing_run == run {
                            close = Some(j + run);
                            break;
                        }
                        j += closing_run;
                    } else {
                        j += 1;
                    }
                }
                match close {
                    Some(end) => {
                        atoms.push((i, end));
                        nodes.push(leaf_node(MarkdownElementType::CodeSpan, (i, end)));
                        i = end;
                    }
                    None => i += run,
                }
            }
            b'<' => {
                if let Some(end) = autolink_end(s, i) {
                    atoms.push((i, end));
                    nodes.push(leaf_node(MarkdownElementType::AutoLink, (i, end)));
                    i = end;
                } else if let Some(end) = html_tag_end(s, i) {
                    atoms.push((i, end));
                    i = end;
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }

    let is_bracket = |i: usize, b: u8| bytes[i] == b && !escaped[i];
    let mut links: Vec<(usize, usize)> = Vec::new();
    // Emphasis regions: the whole content and the interiors of link texts and labels.
    let mut regions: Vec<(usize, usize)> = vec![(start, bytes.len())];

    let mut i = start;
    while i < bytes.len() {
        if let Some(&(_, end)) = atoms.iter().find(|&&(s, _)| s == i) {
            i = end;
            continue;
        }
        if is_bracket(i, b'[')
            && let Some((link, end)) = parse_inline_link(s, i, &atoms)
        {
            regions.push((link.children[0].start + 1, link.children[0].end - 1));
            links.push((i, end));
            nodes.push(link);
            i = end;
            continue;
        }
        i += 1;
    }

    let mut i = start;
    while i < bytes.len() {
        if let Some(&(_, end)) = atoms.iter().chain(&links).find(|&&(s, _)| s == i) {
            i = end;
            continue;
        }
        if is_bracket(i, b'[')
            && let Some((link, end)) = parse_reference_link(s, i, &atoms)
            && !links.iter().any(|&(ls, le)| ls < end && i < le)
        {
            regions.push((link.children[0].start + 1, link.children[0].end - 1));
            links.push((i, end));
            nodes.push(link);
            i = end;
            continue;
        }
        i += 1;
    }

    let opaque: Vec<(usize, usize)> = atoms.iter().chain(&links).copied().collect();
    for &(region_start, region_end) in &regions {
        // The top-level region skips links as a whole; link interiors are regions themselves.
        let skipped: Vec<(usize, usize)> = opaque
            .iter()
            .copied()
            .filter(|&(os, oe)| os >= region_start && oe <= region_end)
            .collect();
        process_emphasis(s, &escaped, region_start, region_end, &skipped, &mut nodes);
    }

    nest(nodes)
}

fn parse_inline_link(
    s: &str,
    pos: usize,
    atoms: &[(usize, usize)],
) -> Option<(MarkdownNode, usize)> {
    let bytes = s.as_bytes();
    let text_end = link_text_end(s, pos, atoms)?;
    if bytes.get(text_end) != Some(&b'(') {
        return None;
    }
    let mut children = vec![leaf_node(MarkdownElementType::LinkText, (pos, text_end))];
    let skip_ws = |i: usize| {
        let i = skip_line_ws(s, i);
        if bytes.get(i) == Some(&b'\n') {
            skip_line_ws(s, i + 1)
        } else {
            i
        }
    };
    let mut i = skip_ws(text_end + 1);
    let dest_end = link_destination_end(s, i, true)?;
    if dest_end > i {
        children.push(leaf_node(
            MarkdownElementType::LinkDestination,
            (i, dest_end),
        ));
        i = skip_ws(dest_end);
    }
    if let Some(title_end) = link_title_end(s, i) {
        children.push(leaf_node(MarkdownElementType::LinkTitle, (i, title_end)));
        i = skip_ws(title_end);
    }
    if bytes.get(i) != Some(&b')') {
        return None;
    }
    let end = i + 1;
    Some((
        MarkdownNode {
            kind: MarkdownElementType::InlineLink,
            start: pos,
            end,
            children,
        },
        end,
    ))
}

fn parse_reference_link(
    s: &str,
    pos: usize,
    atoms: &[(usize, usize)],
) -> Option<(MarkdownNode, usize)> {
    let bytes = s.as_bytes();
    if let Some(text_end) = link_text_end(s, pos, atoms)
        && let Some(label_end) = link_label_end(s, text_end, atoms)
    {
        let children = vec![
            leaf_node(MarkdownElementType::LinkText, (pos, text_end)),
            leaf_node(MarkdownElementType::LinkLabel, (text_end, label_end)),
        ];
        let node = MarkdownNode {
            kind: MarkdownElementType::FullReferenceLink,
            start: pos,
            end: label_end,
            children,
        };
        return Some((node, label_end));
    }
    let label_end = link_label_end(s, pos, atoms)?;
    let end = if bytes.get(label_end..label_end + 2) == Some(b"[]") {
        label_end + 2
    } else {
        label_end
    };
    let node = MarkdownNode {
        kind: MarkdownElementType::ShortReferenceLink,
        start: pos,
        end,
        children: vec![leaf_node(MarkdownElementType::LinkLabel, (pos, label_end))],
    };
    Some((node, end))
}

struct Delimiter {
    ch: u8,
    start: usize,
    count: usize,
    /// Chars not yet used, taken from the end of openers and the start of closers.
    open_left: usize,
    close_left: usize,
    can_open: bool,
    can_close: bool,
}

fn char_before(s: &str, pos: usize) -> char {
    s[..pos].chars().next_back().unwrap_or(' ')
}

fn char_after(s: &str, pos: usize) -> char {
    s[pos..].chars().next().unwrap_or(' ')
}

fn is_unicode_punctuation(c: char) -> bool {
    c.is_ascii_punctuation() || (!c.is_ascii() && !c.is_alphanumeric() && !c.is_whitespace())
}

/// The CommonMark "process emphasis" procedure over the delimiter runs in `region`.
fn process_emphasis(
    s: &str,
    escaped: &[bool],
    region_start: usize,
    region_end: usize,
    opaque: &[(usize, usize)],
    nodes: &mut Vec<MarkdownNode>,
) {
    let bytes = s.as_bytes();
    let mut delimiters: Vec<Delimiter> = Vec::new();
    let mut i = region_start;
    while i < region_end {
        if let Some(&(_, end)) = opaque.iter().find(|&&(start, _)| start == i) {
            i = end;
            continue;
        }
        let ch = bytes[i];
        if !matches!(ch, b'*' | b'_') || escaped[i] {
            i += 1;
            continue;
        }
        let count = bytes[i..region_end]
            .iter()
            .take_while(|&&b| b == ch)
            .count();
        let before = char_before(s, i);
        let after = char_after(s, i + count);
        let left_flanking = !after.is_whitespace()
            && (!is_unicode_punctuation(after)
                || before.is_whitespace()
                || is_unicode_punctuation(before));
        let right_flanking = !before.is_whitespace()
            && (!is_unicode_punctuation(before)
                || after.is_whitespace()
                || is_unicode_punctuation(after));
        let (can_open, can_close) = if ch == b'*' {
            (left_flanking, right_flanking)
        } else {
            (
                left_flanking && (!right_flanking || is_unicode_punctuation(before)),
                right_flanking && (!left_flanking || is_unicode_punctuation(after)),
            )
        };
        delimiters.push(Delimiter {
            ch,
            start: i,
            count,
            open_left: count,
            close_left: count,
            can_open,
            can_close,
        });
        i += count;
    }

    let mut openers_bottom = [0usize; 2];
    let mut current = 0;
    while current < delimiters.len() {
        let closer = &delimiters[current];
        if !closer.can_close || closer.close_left == 0 {
            current += 1;
            continue;
        }
        let bottom_index = usize::from(closer.ch == b'_');
        let opener = (openers_bottom[bottom_index]..current).rev().find(|&j| {
            let opener = &delimiters[j];
            opener.ch == closer.ch
                && opener.can_open
                && opener.open_left > 0
                && !((opener.can_close || closer.can_open)
                    && (opener.count + closer.count).is_multiple_of(3)
                    && !(opener.count.is_multiple_of(3) && closer.count.is_multiple_of(3)))
        });
        let Some(j) = opener else {
            openers_bottom[bottom_index] = current;
            current += 1;
            continue;
        };
        let used = if delimiters[j].open_left >= 2 && delimiters[current].close_left >= 2 {
            2
        } else {
            1
        };
        let opener = &delimiters[j];
        let start = opener.start + opener.open_left - used;
        let closer = &delimiters[current];
        let end = closer.start + (closer.count - closer.close_left) + used;
        nodes.push(leaf_node(
            if used == 2 {
                MarkdownElementType::Strong
            } else {
                MarkdownElementType::Emph
            },
            (start, end),
        ));
        delimiters[j].open_left -= used;
        delimiters[current].close_left -= used;
        for delimiter in &mut delimiters[j + 1..current] {
            delimiter.open_left = 0;
            delimiter.close_left = 0;
        }
        if delimiters[current].close_left == 0 {
            current += 1;
        }
    }
}

/// Builds the tree of `nodes` from their ranges; nodes with children keep them.
fn nest(mut nodes: Vec<MarkdownNode>) -> Vec<MarkdownNode> {
    fn rank(kind: MarkdownElementType) -> u8 {
        match kind {
            MarkdownElementType::InlineLink
            | MarkdownElementType::FullReferenceLink
            | MarkdownElementType::ShortReferenceLink
            | MarkdownElementType::AutoLink => 0,
            MarkdownElementType::LinkText
            | MarkdownElementType::LinkLabel
            | MarkdownElementType::LinkDestination
            | MarkdownElementType::LinkTitle => 1,
            MarkdownElementType::Strong | MarkdownElementType::Emph => 2,
            _ => 3,
        }
    }
    let mut flat = Vec::new();
    fn flatten(node: MarkdownNode, flat: &mut Vec<MarkdownNode>) {
        let MarkdownNode {
            kind,
            start,
            end,
            children,
        } = node;
        flat.push(MarkdownNode {
            kind,
            start,
            end,
            children: Vec::new(),
        });
        for child in children {
            flatten(child, flat);
        }
    }
    for node in nodes.drain(..) {
        flatten(node, &mut flat);
    }
    flat.sort_by_key(|node| (node.start, std::cmp::Reverse(node.end), rank(node.kind)));

    let mut roots: Vec<MarkdownNode> = Vec::new();
    let mut stack: Vec<MarkdownNode> = Vec::new();
    for node in flat {
        while let Some(top) = stack.last() {
            if node.start >= top.end {
                let done = stack.pop().expect("non-empty stack");
                match stack.last_mut() {
                    Some(parent) => parent.children.push(done),
                    None => roots.push(done),
                }
            } else {
                break;
            }
        }
        if stack.last().is_some_and(|top| node.end > top.end) {
            continue;
        }
        stack.push(node);
    }
    while let Some(done) = stack.pop() {
        match stack.last_mut() {
            Some(parent) => parent.children.push(done),
            None => roots.push(done),
        }
    }
    roots
}
