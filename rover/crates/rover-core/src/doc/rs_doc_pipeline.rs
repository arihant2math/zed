//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/doc/RsDocPipeline.kt

use std::fmt::Write as _;
use std::ops::Range;
use std::sync::LazyLock;

use pulldown_cmark::{
    Alignment, BrokenLink, CodeBlockKind, CowStr, Event, LinkType, Options, Parser, Tag, TagEnd,
};
use regex::{Captures, Regex};
use rover_cargo::util::AutoInjectedCrates;
use rover_db::RoverDb;
use rover_syntax::doc_syntax::RsDocKind;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsPath;
use rover_syntax::lexer::{Lexer, RsLexer};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{
    RS_ALL_STRING_LITERALS, RS_COMMENTS, RS_DOC_COMMENTS, RS_INNER_DOC_COMMENTS, RS_KEYWORDS,
    RS_OUTER_DOC_COMMENTS,
};
use rustc_hash::FxHashMap;

use crate::doc::psi::{RsDocComment, RsDocCommentExt};
use crate::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use crate::psi::ext::{
    AnyRsQualifiedNamedElement, PsiElementSyntaxElementExt, RsDocAndAttributeOwner, RsQualifiedName,
};
use crate::stubs::stub_implementations::RsStubLiteralKind;
use crate::types::ty::TyPrimitive;

const PSI_ELEMENT_PROTOCOL: &str = "psi_element://";

/// Scheme and host of the base URI that relative links are resolved against. The scheme must
/// be valid for `URI`, unlike [`PSI_ELEMENT_PROTOCOL`] which contains `_`, and it identifies
/// relative links to language items among other links.
const TMP_URI_PREFIX: &str = "psi://element/";

const CODE_SNIPPET_INDENT: u32 = 20;
const LIGHT_THEME_ALPHA: f64 = 0.6;
const DARK_THEME_ALPHA: f64 = 0.78;

/// The background of the code snippets, the default background of the color scheme the
/// highlighting of [`highlight_code`] is designed for.
const DEFAULT_BACKGROUND: Rgb = (0xFF, 0xFF, 0xFF);

static COLOR_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"color:\s*#([0-9A-Fa-f]{3,})").expect("invariant: the pattern is a valid regex")
});

/// An sRGB color as `(red, green, blue)`.
type Rgb = (u8, u8, u8);

pub trait RsDocPipelineRsDocAndAttributeOwnerExt {
    /// The documentation text of the element, with the decoration of every doc comment and doc
    /// attribute removed.
    fn documentation(&self, db: &RoverDb, with_inner: bool) -> String;

    fn documentation_as_html(
        &self,
        db: &RoverDb,
        original_element: &PsiNode<RsNode>,
        render_mode: RsDocRenderMode,
    ) -> Option<String>;

    /// The elements that contribute to the documentation of the element: its doc attributes and
    /// doc comments, in the order `rustdoc` concatenates them.
    fn doc_elements(&self, db: &RoverDb, with_inner: bool)
    -> impl Iterator<Item = PsiNode<RsNode>>;
}

impl<T: RsDocAndAttributeOwner + ?Sized> RsDocPipelineRsDocAndAttributeOwnerExt for T {
    fn documentation(&self, db: &RoverDb, with_inner: bool) -> String {
        let owner = self.syntax(db);
        let mut lines: Vec<String> = Vec::new();
        for element in doc_syntax_elements(&owner, with_inner) {
            let text = match &element {
                SyntaxElement::Node(node) if is_attr(node) => {
                    doc_attr(node).map(|text| (RsDocKind::Attr, text))
                }
                _ => SyntaxKind::from_raw(element.kind())
                    .and_then(RsDocKind::of)
                    .map(|kind| (kind, element.text())),
            };
            if let Some((kind, text)) = text {
                lines.extend(kind.remove_decoration(&text).into_iter().map(str::to_owned));
            }
        }
        lines.join("\n")
    }

    fn documentation_as_html(
        &self,
        db: &RoverDb,
        original_element: &PsiNode<RsNode>,
        render_mode: RsDocRenderMode,
    ) -> Option<String> {
        documentation_as_html_from_text(
            db,
            &self.documentation(db, true),
            original_element,
            render_mode,
        )
    }

    fn doc_elements(
        &self,
        db: &RoverDb,
        with_inner: bool,
    ) -> impl Iterator<Item = PsiNode<RsNode>> {
        let owner = self.syntax(db);
        doc_syntax_elements(&owner, with_inner)
            .into_iter()
            .filter_map(SyntaxElement::into_node)
            .map(|node| PsiNode::new(RsNode::from(node)))
            .collect::<Vec<_>>()
            .into_iter()
    }
}

pub trait RsDocPipelineRsDocCommentExt {
    fn documentation_as_html(&self, db: &RoverDb, render_mode: RsDocRenderMode) -> Option<String>;
}

impl RsDocPipelineRsDocCommentExt for PsiNode<RsDocComment> {
    fn documentation_as_html(&self, db: &RoverDb, render_mode: RsDocRenderMode) -> Option<String> {
        let owner = self.owner(db)?;
        let documentation_text = RsDocKind::of(self.kind())?
            .remove_decoration(&self.text(db))
            .join("\n");
        documentation_as_html_from_text(db, &documentation_text, &owner.psi(), render_mode)
    }
}

/// Renders markdown documentation to HTML. `context` is the element the documentation belongs
/// to: relative links are resolved against its qualified name.
fn documentation_as_html_from_text(
    db: &RoverDb,
    raw_documentation_text: &str,
    context: &PsiNode<RsNode>,
    render_mode: RsDocRenderMode,
) -> Option<String> {
    let std_path = || format!("{}/", AutoInjectedCrates::STD);
    let path = if let Some(element) = AnyRsQualifiedNamedElement::from_psi_node(context.clone()) {
        RsQualifiedName::from_rs_qualified_named_element(db, &element).map(|it| it.to_url_path())
    } else if let Some(path) = context.cast::<RsPath>() {
        // documentation generation for primitive types via the corresponding module
        TyPrimitive::from_path(db, &path, true, None)?;
        Some(std_path())
    } else if SyntaxElement::Node(context.syntax(db)).is_keyword_like(db) {
        // documentation generation for keywords
        Some(std_path())
    } else {
        return None;
    };
    let base_uri = path
        .map(|path| format!("{TMP_URI_PREFIX}{path}"))
        .filter(|uri| is_valid_uri(uri));

    let flavour = RustDocMarkdownFlavourDescriptor::new(base_uri, render_mode);
    Some(
        flavour
            .render_html(raw_documentation_text)
            .replace(TMP_URI_PREFIX, PSI_ELEMENT_PROTOCOL),
    )
}

/// The elements that contribute to the documentation of `owner`, in the order `rustdoc`
/// appends them.
fn doc_syntax_elements(owner: &SyntaxNode, with_inner: bool) -> Vec<SyntaxElement> {
    // rustdoc appends the contents of each doc comment and doc attribute in order
    // so we have to resolve these attributes that are edge-bound at the top of the
    // children list.
    let mut elements: Vec<SyntaxElement> = owner
        .children_with_tokens()
        // All these outer elements have been edge bound; if we reach something that isn't one
        // of these, we have reached the actual parse children of this item.
        .take_while(|element| {
            let kind = element.kind();
            kind == SyntaxKind::OUTER_ATTR.raw()
                || kind == SyntaxKind::WHITE_SPACE.raw()
                || RS_COMMENTS.contains(kind)
        })
        .filter(|element| is_doc_element(element, SyntaxKind::OUTER_ATTR, RS_OUTER_DOC_COMMENTS))
        .collect();
    if with_inner {
        // Next, we have to consider inner comments and meta. These, like the outer case, are
        // appended in lexical order, after the outer elements. This only applies to functions
        // and modules.
        let child_block = owner
            .children()
            .find(|child| child.kind() == SyntaxKind::BLOCK.raw())
            .unwrap_or_else(|| owner.clone());
        elements.extend(child_block.children_with_tokens().filter(|element| {
            is_doc_element(element, SyntaxKind::INNER_ATTR, RS_INNER_DOC_COMMENTS)
        }));
    }
    elements
}

fn is_doc_element(element: &SyntaxElement, attr_kind: SyntaxKind, doc_comments: TokenSet) -> bool {
    match element {
        SyntaxElement::Node(node) if node.kind() == attr_kind.raw() => is_doc_attr(node),
        _ => doc_comments.contains(element.kind()),
    }
}

fn is_attr(node: &SyntaxNode) -> bool {
    node.kind() == SyntaxKind::OUTER_ATTR.raw() || node.kind() == SyntaxKind::INNER_ATTR.raw()
}

fn meta_item_of(attr: &SyntaxNode) -> Option<SyntaxNode> {
    attr.children()
        .find(|child| child.kind() == SyntaxKind::META_ITEM.raw())
}

/// `RsAttr.isDocAttr`: the name of the meta item is `doc`.
fn is_doc_attr(attr: &SyntaxNode) -> bool {
    meta_item_of(attr).is_some_and(|meta_item| meta_item_name(&meta_item).as_deref() == Some("doc"))
}

/// `RsAttr.docAttr`: the value of `#[doc = "..."]`.
fn doc_attr(attr: &SyntaxNode) -> Option<String> {
    let meta_item = meta_item_of(attr)?;
    if meta_item_name(&meta_item).as_deref() != Some("doc") {
        return None;
    }
    let lit_expr = meta_item
        .children()
        .find(|child| child.kind() == SyntaxKind::LIT_EXPR.raw())?;
    RsStubLiteralKind::of_lit_expr(&lit_expr)?
        .string_value()
        .map(str::to_owned)
}

/// `RsMetaItemPsiOrStub.name`: the name of the meta item path, unless it has several segments.
fn meta_item_name(meta_item: &SyntaxNode) -> Option<String> {
    let path = meta_item
        .children()
        .find(|child| child.kind() == SyntaxKind::PATH.raw())?;
    let mut name = None;
    for token in path
        .children_with_tokens()
        .filter_map(SyntaxElement::into_token)
    {
        let kind = token.kind();
        if kind == SyntaxKind::COLONCOLON.raw() {
            return None;
        }
        if [
            SyntaxKind::IDENTIFIER,
            SyntaxKind::SELF,
            SyntaxKind::SUPER,
            SyntaxKind::CSELF,
            SyntaxKind::CRATE,
        ]
        .iter()
        .any(|it| it.raw() == kind)
        {
            name = Some(token.text().to_owned());
        }
    }
    name
}

/// The markdown flavour of Rust documentation: GFM with Rust specific rendering of headers,
/// code fences and links.
struct RustDocMarkdownFlavourDescriptor {
    uri: Option<String>,
    render_mode: RsDocRenderMode,
    gfm: Options,
}

impl RustDocMarkdownFlavourDescriptor {
    fn new(uri: Option<String>, render_mode: RsDocRenderMode) -> RustDocMarkdownFlavourDescriptor {
        RustDocMarkdownFlavourDescriptor {
            uri,
            render_mode,
            gfm: Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS,
        }
    }

    fn render_html(&self, text: &str) -> String {
        self.render(text, false)
    }

    /// Renders `text` without wrapping it into a paragraph.
    fn render_inline(&self, text: &str) -> String {
        self.render(text, true)
    }

    fn render(&self, text: &str, inline_only: bool) -> String {
        let parser = Parser::new_with_broken_link_callback(text, self.gfm, Some(implied_link));
        let mut renderer = HtmlRenderer {
            code_fences: RsCodeFenceProvider::new(self.render_mode),
            reference_links: RsReferenceLinksGeneratingProvider::new(
                LinkMap::default(),
                self.uri.clone(),
                true,
            ),
            inline_links: RsInlineLinkGeneratingProvider::new(self.uri.clone(), true),
            uri: self.uri.as_deref(),
            inline_only,
            out: String::new(),
            heading_tag: "",
            code_block: None,
            image: None,
            table_alignments: Vec::new(),
            table_cell: 0,
            in_table_head: false,
        };
        for (event, range) in parser.into_offset_iter() {
            renderer.event(text, event, range);
        }
        renderer.out
    }
}

/// Reference links without a matching link reference definition (see
/// <https://rust-lang.github.io/rfcs/1946-intra-rustdoc-links.html#implied-shortcut-reference-links>)
/// so `[Iterator]` is the same as `[Iterator](Iterator)`.
fn implied_link(link: BrokenLink<'_>) -> Option<(CowStr<'_>, CowStr<'_>)> {
    let link_text = remove_surrounding(&link.reference, "`", "`");
    if !link_is_probably_valid_rust_path(link_text) {
        return None;
    }
    Some((
        CowStr::Boxed(replace_entities(link_text).into_boxed_str()),
        CowStr::Borrowed(""),
    ))
}

struct CodeBlock {
    fenced: bool,
    text: String,
}

struct Image {
    destination: String,
    title: String,
    alt: String,
}

struct HtmlRenderer<'a> {
    code_fences: RsCodeFenceProvider,
    reference_links: RsReferenceLinksGeneratingProvider,
    inline_links: RsInlineLinkGeneratingProvider,
    uri: Option<&'a str>,
    inline_only: bool,
    out: String,
    heading_tag: &'static str,
    code_block: Option<CodeBlock>,
    image: Option<Image>,
    table_alignments: Vec<Alignment>,
    table_cell: usize,
    in_table_head: bool,
}

impl HtmlRenderer<'_> {
    fn separate(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
    }

    fn end_block(&mut self) {
        self.separate();
    }

    fn event(&mut self, text: &str, event: Event<'_>, range: Range<usize>) {
        if let Some(image) = &mut self.image {
            match event {
                Event::End(TagEnd::Image) => {
                    let image = self.image.take().expect("invariant: checked above");
                    let src = make_absolute_url(self.uri, true, &image.destination);
                    let _ = write!(
                        self.out,
                        "<img src=\"{}\" alt=\"{}\"",
                        escape_html(&src),
                        escape_html(&image.alt)
                    );
                    if !image.title.is_empty() {
                        let _ = write!(self.out, " title=\"{}\"", escape_html(&image.title));
                    }
                    self.out.push_str(" />");
                }
                Event::Text(text) | Event::Code(text) => image.alt.push_str(&text),
                Event::SoftBreak | Event::HardBreak => image.alt.push(' '),
                _ => {}
            }
            return;
        }
        if let Some(code_block) = &mut self.code_block {
            match event {
                Event::End(TagEnd::CodeBlock) => {
                    let code_block = self.code_block.take().expect("invariant: checked above");
                    if code_block.fenced {
                        self.code_fences
                            .process_node(&mut self.out, &code_block.text);
                    } else {
                        self.out.push_str("<pre><code>");
                        self.out.push_str(&escape_html(&code_block.text));
                        self.out.push_str("</code></pre>");
                    }
                }
                Event::Text(text) => code_block.text.push_str(&text),
                _ => {}
            }
            return;
        }
        match event {
            Event::Start(tag) => self.start(text, tag, range),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => self.out.push_str(&escape_html(&text)),
            Event::Code(code) => {
                let _ = write!(self.out, "<code>{}</code>", escape_html(&code));
            }
            Event::Html(html) | Event::InlineHtml(html) => self.out.push_str(&html),
            Event::SoftBreak => self.out.push('\n'),
            Event::HardBreak => self.out.push_str("<br />"),
            Event::Rule => {
                self.separate();
                self.out.push_str("<hr />");
            }
            Event::TaskListMarker(checked) => {
                self.out
                    .push_str("<input type=\"checkbox\" disabled=\"true\"");
                if checked {
                    self.out.push_str(" checked=\"true\"");
                }
                self.out.push_str("/>");
            }
            _ => {}
        }
    }

    fn start(&mut self, text: &str, tag: Tag<'_>, range: Range<usize>) {
        match tag {
            Tag::Paragraph if !self.inline_only => {
                self.separate();
                self.out.push_str("<p>");
            }
            Tag::Heading { level, .. } => {
                self.separate();
                let level = level as usize;
                // h1 and h2 are too large
                let atx = text[range].trim_start().starts_with('#');
                self.heading_tag = match (atx, level) {
                    (true, 1) => "h2",
                    (true, 2) => "h3",
                    (_, 1) => "h1",
                    (_, 2) => "h2",
                    (_, 3) => "h3",
                    (_, 4) => "h4",
                    (_, 5) => "h5",
                    _ => "h6",
                };
                let _ = write!(self.out, "<{}>", self.heading_tag);
            }
            Tag::BlockQuote(_) => {
                self.separate();
                self.out.push_str("<blockquote>");
            }
            Tag::CodeBlock(kind) => {
                self.separate();
                self.code_block = Some(CodeBlock {
                    fenced: matches!(kind, CodeBlockKind::Fenced(_)),
                    text: String::new(),
                });
            }
            Tag::HtmlBlock => self.separate(),
            Tag::List(None) => {
                self.separate();
                self.out.push_str("<ul>");
            }
            Tag::List(Some(1)) => {
                self.separate();
                self.out.push_str("<ol>");
            }
            Tag::List(Some(start)) => {
                self.separate();
                let _ = write!(self.out, "<ol start=\"{start}\">");
            }
            Tag::Item => {
                self.separate();
                self.out.push_str("<li>");
            }
            Tag::Table(alignments) => {
                self.separate();
                self.table_alignments = alignments;
                self.out.push_str("<table>");
            }
            Tag::TableHead => {
                self.in_table_head = true;
                self.table_cell = 0;
                self.out.push_str("\n<thead>\n<tr>");
            }
            Tag::TableRow => {
                self.table_cell = 0;
                self.out.push_str("\n<tr>");
            }
            Tag::TableCell => {
                let tag = if self.in_table_head { "th" } else { "td" };
                let align = match self.table_alignments.get(self.table_cell) {
                    Some(Alignment::Left) => " align=\"left\"",
                    Some(Alignment::Center) => " align=\"center\"",
                    Some(Alignment::Right) => " align=\"right\"",
                    _ => "",
                };
                let _ = write!(self.out, "\n<{tag}{align}>");
            }
            Tag::Emphasis => self.out.push_str("<em>"),
            Tag::Strong => self.out.push_str("<strong>"),
            Tag::Strikethrough => self.out.push_str("<del>"),
            Tag::Link {
                link_type,
                dest_url,
                title,
                ..
            } => {
                let info = RenderInfo {
                    link_text: 0..0,
                    destination: dest_url.into_string(),
                    title: (!title.is_empty()).then(|| title.into_string()),
                };
                let open = match link_type {
                    LinkType::Inline => self.inline_links.open_tag(&info),
                    LinkType::Autolink => open_anchor(None, false, &info),
                    LinkType::Email => {
                        let info = RenderInfo {
                            destination: format!("mailto:{}", info.destination),
                            ..info
                        };
                        open_anchor(None, false, &info)
                    }
                    _ => self.reference_links.open_tag(&info),
                };
                self.out.push_str(&open);
            }
            Tag::Image {
                dest_url, title, ..
            } => {
                self.image = Some(Image {
                    destination: dest_url.into_string(),
                    title: title.into_string(),
                    alt: String::new(),
                });
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph if !self.inline_only => self.out.push_str("</p>"),
            TagEnd::Heading(_) => {
                let _ = write!(self.out, "</{}>", self.heading_tag);
            }
            TagEnd::BlockQuote(_) => {
                self.end_block();
                self.out.push_str("</blockquote>");
            }
            TagEnd::List(ordered) => {
                self.end_block();
                self.out.push_str(if ordered { "</ol>" } else { "</ul>" });
            }
            TagEnd::Item => self.out.push_str("</li>"),
            TagEnd::Table => {
                self.out.push_str("\n</tbody>\n</table>");
            }
            TagEnd::TableHead => {
                self.in_table_head = false;
                self.out.push_str("\n</tr>\n</thead>\n<tbody>");
            }
            TagEnd::TableRow => self.out.push_str("\n</tr>"),
            TagEnd::TableCell => {
                let tag = if self.in_table_head { "th" } else { "td" };
                let _ = write!(self.out, "</{tag}>");
                self.table_cell += 1;
            }
            TagEnd::Emphasis => self.out.push_str("</em>"),
            TagEnd::Strong => self.out.push_str("</strong>"),
            TagEnd::Strikethrough => self.out.push_str("</del>"),
            TagEnd::Link => self.out.push_str("</a>"),
            _ => {}
        }
    }
}

/// Renders fenced code blocks as highlighted HTML.
struct RsCodeFenceProvider {
    render_mode: RsDocRenderMode,
}

impl RsCodeFenceProvider {
    fn new(render_mode: RsDocRenderMode) -> RsCodeFenceProvider {
        RsCodeFenceProvider { render_mode }
    }

    /// Appends the HTML of the code fence with the content `code` to `out`.
    fn process_node(&self, out: &mut String, code: &str) {
        let mut code_text = String::new();
        let mut skip_next_eol = false;
        let mut last_child_was_content = false;

        // The children of the code fence are the content of each line and the line breaks.
        let children = code.split_inclusive('\n').flat_map(|line| {
            let (content, eol) = match line.strip_suffix('\n') {
                Some(content) => (content, true),
                None => (line, false),
            };
            let content = (!content.is_empty()).then_some((true, content));
            content.into_iter().chain(eol.then_some((false, "\n")))
        });

        for (is_content, raw_line) in children {
            if skip_next_eol && !is_content {
                skip_next_eol = false;
                continue;
            }
            // `cargo doc` has special rules for code lines which start with `#`:
            //   * `# ` prefix is used to mark lines that should be skipped in rendered
            //     documentation.
            //   * `##` prefix is converted to `#`
            // See https://github.com/rust-lang/rust/blob/5182cc1ca65d05f16ee5e1529707ac6f63233ca9/src/librustdoc/html/markdown.rs#L114
            // for more details
            let trimmed_line = raw_line.trim_start();
            let code_line = if trimmed_line.starts_with('#')
                && trimmed_line[1..].chars().next().is_none_or(|c| c == ' ')
            {
                skip_next_eol = true;
                continue;
            } else if trimmed_line.starts_with("##") {
                &trimmed_line[1..]
            } else {
                raw_line
            };

            code_text.push_str(code_line);
            last_child_was_content = is_content;
        }
        if last_child_was_content {
            code_text.push('\n');
        }

        out.push_str(&self.convert_to_html_with_highlighting(&code_text));
    }

    fn convert_to_html_with_highlighting(&self, code_text: &str) -> String {
        let html = highlight_code(code_text).replacen(
            "<pre>",
            &format!("<pre style=\"text-indent: {CODE_SNIPPET_INDENT}px;\">"),
            1,
        );

        match self.render_mode {
            RsDocRenderMode::InlineDocComment => Self::dim_colors(&html, DEFAULT_BACKGROUND),
            RsDocRenderMode::QuickDocPopup => html,
        }
    }

    fn dim_colors(html: &str, default_background: Rgb) -> String {
        let alpha = if Self::is_color_scheme_dark(default_background) {
            DARK_THEME_ALPHA
        } else {
            LIGHT_THEME_ALPHA
        };

        COLOR_PATTERN
            .replace_all(html, |result: &Captures<'_>| {
                let Some(fg_color) = color_from_hex(&result[1]) else {
                    return result[0].to_owned();
                };
                let final_color = mix_colors(default_background, fg_color, alpha);
                format!("color: #{}", color_to_hex(final_color))
            })
            .into_owned()
    }

    fn is_color_scheme_dark(default_background: Rgb) -> bool {
        (luminance(default_background) + 0.05) / 0.05 < 4.5
    }
}

/// `ColorHexUtil.fromHexOrNull`, ignoring the alpha channel.
fn color_from_hex(hex: &str) -> Option<Rgb> {
    let digit = |i: usize| {
        hex.as_bytes()
            .get(i)
            .and_then(|&b| (b as char).to_digit(16))
    };
    let short = |i: usize| digit(i).map(|d| (17 * d) as u8);
    let long = |i: usize| Some((16 * digit(i)? + digit(i + 1)?) as u8);
    match hex.len() {
        3 | 4 => Some((short(0)?, short(1)?, short(2)?)),
        6 | 8 => Some((long(0)?, long(2)?, long(4)?)),
        _ => None,
    }
}

fn color_to_hex((red, green, blue): Rgb) -> String {
    format!("{red:02x}{green:02x}{blue:02x}")
}

/// `ColorUtil.mix`: the color `balance` of the way from `c1` to `c2`.
fn mix_colors(c1: Rgb, c2: Rgb, balance: f64) -> Rgb {
    if balance <= 0.0 {
        return c1;
    }
    if balance >= 1.0 {
        return c2;
    }
    let mix = |v0: u8, v1: u8| {
        if v0 == v1 {
            return v0;
        }
        let delta = (balance * (f64::from(v1) - f64::from(v0)) + 0.5).floor();
        (f64::from(v0) + delta) as u8
    };
    (mix(c1.0, c2.0), mix(c1.1, c2.1), mix(c1.2, c2.2))
}

/// The relative luminance of a color, see
/// <https://www.w3.org/TR/2008/REC-WCAG20-20081211/#relativeluminancedef>.
fn luminance((red, green, blue): Rgb) -> f64 {
    let linear = |value: u8| {
        let value = f64::from(value) / 255.0;
        if value <= 0.03928 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    linear(red) * 0.2126 + linear(green) * 0.7152 + linear(blue) * 0.0722
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TextStyle {
    color: Rgb,
    bold: bool,
    italic: bool,
}

fn token_style(kind: SyntaxKind) -> Option<TextStyle> {
    let style = |color, bold, italic| {
        Some(TextStyle {
            color,
            bold,
            italic,
        })
    };
    let raw = kind.raw();
    if RS_KEYWORDS.contains(raw) || matches!(kind, SyntaxKind::TRUE | SyntaxKind::FALSE) {
        style((0x00, 0x00, 0x80), true, false)
    } else if RS_ALL_STRING_LITERALS.contains(raw)
        || matches!(kind, SyntaxKind::CHAR_LITERAL | SyntaxKind::BYTE_LITERAL)
    {
        style((0x06, 0x7D, 0x17), false, false)
    } else if matches!(
        kind,
        SyntaxKind::INTEGER_LITERAL | SyntaxKind::FLOAT_LITERAL
    ) {
        style((0x17, 0x50, 0xEB), false, false)
    } else if RS_COMMENTS.contains(raw) || RS_DOC_COMMENTS.contains(raw) {
        style((0x8C, 0x8C, 0x8C), false, true)
    } else if kind == SyntaxKind::QUOTE_IDENTIFIER {
        style((0x20, 0x99, 0x9D), false, false)
    } else {
        None
    }
}

/// The HTML fragment of `code`: a `<pre>` element with the tokens colored with inline styles.
fn highlight_code(code: &str) -> String {
    fn close_span(out: &mut String, open: &mut Option<TextStyle>) {
        if open.take().is_some() {
            out.push_str("</span>");
        }
    }

    let mut out = String::from("<pre>");
    let mut open: Option<TextStyle> = None;
    let mut lexer = RsLexer::new(code);
    while let Some(kind) = lexer.token_type() {
        let token = &code[lexer.token_start()..lexer.token_end()];
        lexer.advance();

        // whitespace is written as is, and a line break ends the span
        let content_start = token
            .find(|c: char| !c.is_whitespace())
            .unwrap_or(token.len());
        for c in token[..content_start].chars() {
            if c == '\n' {
                close_span(&mut out, &mut open);
            }
            out.push(c);
        }
        let content = &token[content_start..];
        if content.is_empty() {
            continue;
        }

        let style = token_style(kind);
        if style != open {
            close_span(&mut out, &mut open);
            if let Some(style) = style {
                let _ = write!(out, "<span style=\"color:#{};", color_to_hex(style.color));
                if style.bold {
                    out.push_str("font-weight:bold;");
                }
                if style.italic {
                    out.push_str("font-style:italic;");
                }
                out.push_str("\">");
            }
            open = style;
        }
        out.push_str(&escape_html(content));
    }
    close_span(&mut out, &mut open);
    out.push_str("</pre>\n");
    out
}

fn escape_html(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            c => escaped.push(c),
        }
    }
    escaped
}

/// `EntityConverter.replaceEntities(text, processEntities = true, processEscapes = true)`.
fn replace_entities(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(['\\', '&']) {
        result.push_str(&rest[..i]);
        rest = &rest[i..];
        if let Some(escaped) = rest.strip_prefix('\\') {
            match escaped.chars().next() {
                Some(c) if c.is_ascii_punctuation() => {
                    result.push(c);
                    rest = &escaped[c.len_utf8()..];
                }
                _ => {
                    result.push('\\');
                    rest = escaped;
                }
            }
        } else if let Some((c, len)) = parse_entity(rest) {
            result.push(c);
            rest = &rest[len..];
        } else {
            result.push('&');
            rest = &rest[1..];
        }
    }
    result.push_str(rest);
    result
}

/// The character of the entity at the start of `text` and the length of the entity.
fn parse_entity(text: &str) -> Option<(char, usize)> {
    let end = text.find(';')?;
    let name = &text[1..end];
    let c = if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) if (1..=6).contains(&hex.len()) => u32::from_str_radix(hex, 16).ok()?,
            Some(_) => return None,
            None if (1..=7).contains(&number.len()) => number.parse().ok()?,
            None => return None,
        };
        char::from_u32(code)
            .filter(|&c| c != '\0')
            .unwrap_or('\u{FFFD}')
    } else {
        match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            "nbsp" => '\u{A0}',
            "copy" => '\u{A9}',
            "reg" => '\u{AE}',
            "hellip" => '\u{2026}',
            "mdash" => '\u{2014}',
            "ndash" => '\u{2013}',
            _ => return None,
        }
    };
    Some((c, end + 1))
}

/// Kotlin's `removeSurrounding(prefix, suffix)`.
fn remove_surrounding<'a>(text: &'a str, prefix: &str, suffix: &str) -> &'a str {
    if text.len() >= prefix.len() + suffix.len() {
        if let Some(rest) = text.strip_prefix(prefix) {
            if let Some(rest) = rest.strip_suffix(suffix) {
                return rest;
            }
        }
    }
    text
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsDocRenderMode {
    QuickDocPopup,
    InlineDocComment,
}

fn link_is_probably_valid_rust_path(link: &str) -> bool {
    !link.chars().any(|c| "/.#".contains(c) || c.is_whitespace())
}

fn mark_link_as_language_item_if_it_is_rust_path(link: &str) -> String {
    if link_is_probably_valid_rust_path(link) {
        format!("{PSI_ELEMENT_PROTOCOL}{link}")
    } else {
        link.to_owned()
    }
}

/// Whether `text` can be parsed by `java.net.URI`.
fn is_valid_uri(text: &str) -> bool {
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_control() || c == ' ' => return false,
            '"' | '<' | '>' | '\\' | '^' | '`' | '{' | '|' | '}' | '[' | ']' => return false,
            '%' => {
                let digits: Vec<char> = chars.by_ref().take(2).collect();
                if digits.len() != 2 || !digits.iter().all(char::is_ascii_hexdigit) {
                    return false;
                }
            }
            _ => {}
        }
    }
    text.split_once('#')
        .is_none_or(|(_, fragment)| !fragment.contains('#'))
}

/// The parts of a hierarchical URI reference.
struct UriParts<'a> {
    authority: Option<&'a str>,
    path: &'a str,
    query: Option<&'a str>,
    fragment: Option<&'a str>,
}

impl<'a> UriParts<'a> {
    /// Splits a reference without a scheme.
    fn parse(reference: &'a str) -> UriParts<'a> {
        let (rest, fragment) = match reference.split_once('#') {
            Some((rest, fragment)) => (rest, Some(fragment)),
            None => (reference, None),
        };
        let (rest, query) = match rest.split_once('?') {
            Some((rest, query)) => (rest, Some(query)),
            None => (rest, None),
        };
        let (authority, path) = match rest.strip_prefix("//") {
            Some(rest) => {
                let end = rest.find('/').unwrap_or(rest.len());
                (Some(&rest[..end]), &rest[end..])
            }
            None => (None, rest),
        };
        UriParts {
            authority,
            path,
            query,
            fragment,
        }
    }
}

/// `java.net.URI.resolve`: resolves `given` against the hierarchical URI `base` with a scheme
/// and an authority. `None` if `given` is not a valid URI.
fn resolve_uri(base: &str, given: &str) -> Option<String> {
    if !is_valid_uri(given) {
        return None;
    }
    // a reference with a scheme is absolute (or invalid)
    if given
        .find(':')
        .is_some_and(|colon| !given[..colon].contains(['/', '?', '#']))
    {
        return Some(given.to_owned());
    }

    let (scheme, base) = base.split_once(':')?;
    let base = UriParts::parse(base);
    let given = UriParts::parse(given);
    let authority = |authority: Option<&str>| match authority {
        Some(authority) => format!("{scheme}://{authority}"),
        None => format!("{scheme}:"),
    };

    let mut result;
    if given.authority.is_some() {
        result = authority(given.authority);
        result.push_str(given.path);
    } else if given.path.is_empty() && given.query.is_none() && given.fragment.is_some() {
        result = authority(base.authority);
        result.push_str(base.path);
        if let Some(query) = base.query {
            result.push('?');
            result.push_str(query);
        }
        result.push('#');
        result.push_str(given.fragment.unwrap_or_default());
        return Some(result);
    } else {
        result = authority(base.authority);
        if given.path.starts_with('/') {
            result.push_str(given.path);
        } else {
            let directory = base.path.rfind('/').map_or("", |i| &base.path[..=i]);
            result.push_str(&normalize_path(&format!("{directory}{}", given.path)));
        }
    }
    if let Some(query) = given.query {
        result.push('?');
        result.push_str(query);
    }
    if let Some(fragment) = given.fragment {
        result.push('#');
        result.push_str(fragment);
    }
    Some(result)
}

/// `java.net.URI.normalize` for paths.
fn normalize_path(path: &str) -> String {
    let absolute = path.starts_with('/');
    let segments: Vec<&str> = path.split('/').collect();
    let mut normalized: Vec<&str> = Vec::new();
    let mut trailing_slash = false;
    for (i, segment) in segments.iter().enumerate() {
        let last = i + 1 == segments.len();
        trailing_slash = false;
        match *segment {
            "" if i == 0 => {}
            "" => trailing_slash = last,
            "." => trailing_slash = last,
            ".." => {
                if normalized.last().is_some_and(|it| *it != "..") {
                    normalized.pop();
                } else {
                    normalized.push("..");
                }
                trailing_slash = last;
            }
            segment => normalized.push(segment),
        }
    }
    let mut result = String::new();
    if absolute {
        result.push('/');
    }
    result.push_str(&normalized.join("/"));
    if trailing_slash && !normalized.is_empty() {
        result.push('/');
    }
    result
}

/// `LinkGeneratingProvider.makeAbsoluteUrl`.
fn make_absolute_url(base_uri: Option<&str>, resolve_anchors: bool, destination: &str) -> String {
    if destination.starts_with('#') && !resolve_anchors {
        return destination.to_owned();
    }
    base_uri
        .and_then(|base| resolve_uri(base, destination))
        .unwrap_or_else(|| destination.to_owned())
}

/// The opening tag of a link to `info.destination`.
fn open_anchor(base_uri: Option<&str>, resolve_anchors: bool, info: &RenderInfo) -> String {
    let mut tag = format!(
        "<a href=\"{}\"",
        escape_html(&make_absolute_url(
            base_uri,
            resolve_anchors,
            &info.destination
        ))
    );
    if let Some(title) = &info.title {
        let _ = write!(tag, " title=\"{}\"", escape_html(title));
    }
    tag.push('>');
    tag
}

/// Renders the content of a link, the text between the brackets of `text[link_text]`.
fn render_link(
    out: &mut String,
    text: &str,
    base_uri: Option<&str>,
    resolve_anchors: bool,
    info: &RenderInfo,
) {
    out.push_str(&open_anchor(base_uri, resolve_anchors, info));
    let link_text = text
        .get(info.link_text.clone())
        .and_then(|it| it.get(1..it.len().saturating_sub(1)))
        .unwrap_or_default();
    let flavour = RustDocMarkdownFlavourDescriptor::new(
        base_uri.map(str::to_owned),
        RsDocRenderMode::QuickDocPopup,
    );
    out.push_str(&flavour.render_inline(link_text));
    out.push_str("</a>");
}

/// The destination and title of a link reference definition.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LinkInfo {
    pub destination: String,
    pub title: Option<String>,
}

/// Link reference definitions of a document by normalized label.
pub type LinkMap = FxHashMap<String, LinkInfo>;

/// What a link is rendered from: the byte range in the source of the text shown as the link
/// content, the destination and the title.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RenderInfo {
    pub link_text: Range<usize>,
    pub destination: String,
    pub title: Option<String>,
}

/// The key of a label in a [`LinkMap`]: without brackets, with collapsed whitespace and
/// case folded.
fn normalize_label(label: &str) -> String {
    remove_surrounding(label, "[", "]")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Renders reference links (`[text][label]`, `[label]`), treating destinations that look like
/// Rust paths as links to language items.
#[derive(Debug, Clone)]
pub struct RsReferenceLinksGeneratingProvider {
    link_map: LinkMap,
    base_uri: Option<String>,
    resolve_anchors: bool,
}

impl RsReferenceLinksGeneratingProvider {
    pub fn new(
        link_map: LinkMap,
        base_uri: Option<String>,
        resolve_anchors: bool,
    ) -> RsReferenceLinksGeneratingProvider {
        RsReferenceLinksGeneratingProvider {
            link_map,
            base_uri,
            resolve_anchors,
        }
    }

    /// Appends the HTML of the link to `out`.
    pub fn render_link(&self, out: &mut String, text: &str, info: &RenderInfo) {
        let info = RenderInfo {
            destination: mark_link_as_language_item_if_it_is_rust_path(&info.destination),
            ..info.clone()
        };
        render_link(
            out,
            text,
            self.base_uri.as_deref(),
            self.resolve_anchors,
            &info,
        );
    }

    fn open_tag(&self, info: &RenderInfo) -> String {
        let info = RenderInfo {
            destination: mark_link_as_language_item_if_it_is_rust_path(&info.destination),
            ..info.clone()
        };
        open_anchor(self.base_uri.as_deref(), self.resolve_anchors, &info)
    }

    /// The render info of the reference link whose label spans `label` and whose text spans
    /// `link_text` in `text`, or `None` if the link is not a valid reference.
    pub fn get_render_info(
        &self,
        text: &str,
        label: Range<usize>,
        link_text: Option<Range<usize>>,
    ) -> Option<RenderInfo> {
        let label_text = text.get(label.clone())?;
        let key = normalize_label(label_text);
        let link_info = self
            .link_map
            .get(&key)
            .or_else(|| self.link_map.get(&format!("[{key}]")));
        let (link_destination, link_title) = match link_info {
            Some(link_info) => (link_info.destination.clone(), link_info.title.clone()),
            None => {
                // then maybe it's implied shortcut reference link, i.e. shortcut reference link
                // without a matching link reference definition (see
                // https://rust-lang.github.io/rfcs/1946-intra-rustdoc-links.html#implied-shortcut-reference-links)
                // so "[Iterator]" is the same as "[Iterator](Iterator)" and will be eventually
                // rendered as "<a href="psi_element://Iterator">Iterator</a>"
                let link_text =
                    remove_surrounding(remove_surrounding(label_text, "[", "]"), "`", "`");
                if !link_is_probably_valid_rust_path(link_text) {
                    return None;
                }
                (link_text.to_owned(), None)
            }
        };

        Some(RenderInfo {
            link_text: link_text.unwrap_or(label),
            destination: replace_entities(&link_destination),
            title: link_title.map(|title| replace_entities(&title)),
        })
    }
}

/// Renders inline links (`[text](destination)`), treating destinations that look like Rust
/// paths as links to language items.
#[derive(Debug, Clone)]
pub struct RsInlineLinkGeneratingProvider {
    base_uri: Option<String>,
    resolve_anchors: bool,
}

impl RsInlineLinkGeneratingProvider {
    pub fn new(base_uri: Option<String>, resolve_anchors: bool) -> RsInlineLinkGeneratingProvider {
        RsInlineLinkGeneratingProvider {
            base_uri,
            resolve_anchors,
        }
    }

    /// Appends the HTML of the link to `out`.
    pub fn render_link(&self, out: &mut String, text: &str, info: &RenderInfo) {
        let info = RenderInfo {
            destination: mark_link_as_language_item_if_it_is_rust_path(&info.destination),
            ..info.clone()
        };
        render_link(
            out,
            text,
            self.base_uri.as_deref(),
            self.resolve_anchors,
            &info,
        );
    }

    fn open_tag(&self, info: &RenderInfo) -> String {
        let info = RenderInfo {
            destination: mark_link_as_language_item_if_it_is_rust_path(&info.destination),
            ..info.clone()
        };
        open_anchor(self.base_uri.as_deref(), self.resolve_anchors, &info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn html(text: &str, uri: Option<&str>) -> String {
        RustDocMarkdownFlavourDescriptor::new(
            uri.map(str::to_owned),
            RsDocRenderMode::QuickDocPopup,
        )
        .render_html(text)
        .replace(TMP_URI_PREFIX, PSI_ELEMENT_PROTOCOL)
    }

    #[test]
    fn headers_are_shrunk() {
        assert_eq!(
            html("# a\n\n## b\n\n### c", None),
            "<h2>a</h2>\n<h3>b</h3>\n<h3>c</h3>"
        );
        assert_eq!(html("a\n=\n\nb\n-", None), "<h1>a</h1>\n<h2>b</h2>");
    }

    #[test]
    fn implied_shortcut_links() {
        assert_eq!(
            html("See [Iterator] and [`Vec`].", None),
            "<p>See <a href=\"psi_element://Iterator\">Iterator</a> and \
             <a href=\"psi_element://Vec\"><code>Vec</code></a>.</p>"
        );
        assert_eq!(html("a [b c] d", None), "<p>a [b c] d</p>");
    }

    #[test]
    fn links_are_resolved_against_the_base_uri() {
        let base = Some("psi://element/std/vec/struct.Vec.html");
        assert_eq!(
            html(
                "[a](Foo) [b](../enum.Option.html#x) [c](https://rust-lang.org) [d](#y)",
                base
            ),
            "<p><a href=\"psi_element://Foo\">a</a> \
             <a href=\"psi_element://std/enum.Option.html#x\">b</a> \
             <a href=\"https://rust-lang.org\">c</a> \
             <a href=\"psi_element://std/vec/struct.Vec.html#y\">d</a></p>"
        );
    }

    #[test]
    fn reference_definitions() {
        assert_eq!(
            html("[a][x] [x]\n\n[x]: foo::Bar \"title\"\n", None),
            "<p><a href=\"psi_element://foo::Bar\" title=\"title\">a</a> \
             <a href=\"psi_element://foo::Bar\" title=\"title\">x</a></p>"
        );
    }

    #[test]
    fn code_fence_hides_lines() {
        let provider = RsCodeFenceProvider::new(RsDocRenderMode::QuickDocPopup);
        let mut out = String::new();
        provider.process_node(&mut out, "# use foo;\n#\nlet x = 1;\n## attr\n#[a]\n#!\n");
        assert_eq!(
            out,
            "<pre style=\"text-indent: 20px;\"><span style=\"color:#000080;font-weight:bold;\">let </span>x = \
             <span style=\"color:#1750eb;\">1</span>;\n# attr\n#[a]\n#!\n</pre>\n"
        );
    }

    #[test]
    fn code_fence_without_trailing_eol() {
        let provider = RsCodeFenceProvider::new(RsDocRenderMode::QuickDocPopup);
        let mut out = String::new();
        provider.process_node(&mut out, "a < b");
        assert_eq!(out, "<pre style=\"text-indent: 20px;\">a &lt; b\n</pre>\n");
    }

    #[test]
    fn fenced_code_is_highlighted() {
        assert_eq!(
            html("```\nfn f() {}\n```\n", None),
            "<pre style=\"text-indent: 20px;\"><span style=\"color:#000080;font-weight:bold;\">fn </span>f() {}\n</pre>\n"
        );
    }

    #[test]
    fn dims_colors_of_inline_doc_comments() {
        assert_eq!(
            RsCodeFenceProvider::dim_colors("<span style=\"color:#000000;\">", (255, 255, 255)),
            "<span style=\"color: #666666;\">"
        );
        assert_eq!(
            RsCodeFenceProvider::dim_colors("color:#12345;", (255, 255, 255)),
            "color:#12345;"
        );
        assert!(RsCodeFenceProvider::is_color_scheme_dark((
            0x2B, 0x2B, 0x2B
        )));
        assert!(!RsCodeFenceProvider::is_color_scheme_dark((255, 255, 255)));
    }

    #[test]
    fn uri_resolution() {
        let base = "psi://element/a/b/c.html#frag";
        assert_eq!(
            resolve_uri(base, "d.html").as_deref(),
            Some("psi://element/a/b/d.html")
        );
        assert_eq!(
            resolve_uri(base, "../../x").as_deref(),
            Some("psi://element/x")
        );
        assert_eq!(resolve_uri(base, "/x").as_deref(), Some("psi://element/x"));
        assert_eq!(resolve_uri(base, "").as_deref(), Some("psi://element/a/b/"));
        assert_eq!(
            resolve_uri(base, "psi_element://X").as_deref(),
            Some("psi_element://X")
        );
        assert_eq!(resolve_uri(base, "a b"), None);
    }

    #[test]
    fn entities() {
        assert_eq!(
            replace_entities(r"a\*b&amp;c&#65;&unknown;&"),
            "a*b&cA&unknown;&"
        );
    }

    #[test]
    fn render_info_of_references() {
        let mut link_map = LinkMap::default();
        link_map.insert(
            "foo".to_owned(),
            LinkInfo {
                destination: "bar::Baz".to_owned(),
                title: Some("t".to_owned()),
            },
        );
        let provider = RsReferenceLinksGeneratingProvider::new(link_map, None, true);
        let text = "[Foo] [`a::b`] [x.y]";
        assert_eq!(
            provider.get_render_info(text, 0..5, None),
            Some(RenderInfo {
                link_text: 0..5,
                destination: "bar::Baz".to_owned(),
                title: Some("t".to_owned())
            })
        );
        assert_eq!(
            provider
                .get_render_info(text, 6..14, None)
                .map(|it| it.destination),
            Some("a::b".to_owned())
        );
        assert_eq!(provider.get_render_info(text, 15..20, None), None);
    }

    #[test]
    fn rendered_links() {
        let provider = RsInlineLinkGeneratingProvider::new(None, true);
        let text = "[`x`](Foo)";
        let mut out = String::new();
        provider.render_link(
            &mut out,
            text,
            &RenderInfo {
                link_text: 0..5,
                destination: "Foo".to_owned(),
                title: None,
            },
        );
        assert_eq!(out, "<a href=\"psi_element://Foo\"><code>x</code></a>");
    }
}
