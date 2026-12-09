//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/doc/RsDocPipeline.kt

use std::ops::Range;
use std::sync::LazyLock;

use pulldown_cmark::Options;
use regex::Regex;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsAttr;
use rustc_hash::FxHashMap;

use crate::doc::psi::RsDocComment;
use crate::psi::element::{PsiNode, RsNode};
use crate::psi::ext::RsDocAndAttributeOwner;

const PSI_ELEMENT_PROTOCOL: &str = "psi_element://";

const CODE_SNIPPET_INDENT: u32 = 20;
const LIGHT_THEME_ALPHA: f64 = 0.6;
const DARK_THEME_ALPHA: f64 = 0.78;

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
    fn doc_elements(
        &self,
        db: &RoverDb,
        with_inner: bool,
    ) -> impl Iterator<Item = PsiNode<RsNode>>;
}

impl<T: RsDocAndAttributeOwner + ?Sized> RsDocPipelineRsDocAndAttributeOwnerExt for T {
    fn documentation(&self, db: &RoverDb, with_inner: bool) -> String {
        todo!()
    }

    fn documentation_as_html(
        &self,
        db: &RoverDb,
        original_element: &PsiNode<RsNode>,
        render_mode: RsDocRenderMode,
    ) -> Option<String> {
        todo!()
    }

    fn doc_elements(
        &self,
        db: &RoverDb,
        with_inner: bool,
    ) -> impl Iterator<Item = PsiNode<RsNode>> {
        todo!();
        #[allow(unreachable_code)]
        std::iter::empty()
    }
}

pub trait RsDocPipelineRsDocCommentExt {
    fn documentation_as_html(&self, db: &RoverDb, render_mode: RsDocRenderMode) -> Option<String>;
}

impl<T: RsDocComment + ?Sized> RsDocPipelineRsDocCommentExt for T {
    fn documentation_as_html(&self, db: &RoverDb, render_mode: RsDocRenderMode) -> Option<String> {
        todo!()
    }
}

/// Renders markdown documentation to HTML. `context` is the element the documentation belongs
/// to: relative links are resolved against its qualified name and code fences are highlighted
/// in its context.
fn documentation_as_html_from_text(
    db: &RoverDb,
    raw_documentation_text: &str,
    context: &PsiNode<RsNode>,
    render_mode: RsDocRenderMode,
) -> Option<String> {
    todo!()
}

fn is_doc_attr<A: RsAttr>(db: &RoverDb, attr: &PsiNode<A>) -> bool {
    todo!()
}

fn doc_attr<A: RsAttr>(db: &RoverDb, attr: &PsiNode<A>) -> Option<String> {
    todo!()
}

/// The markdown flavour of Rust documentation: GFM with Rust specific rendering of headers,
/// code fences and links.
struct RustDocMarkdownFlavourDescriptor {
    context: PsiNode<RsNode>,
    uri: Option<String>,
    render_mode: RsDocRenderMode,
    gfm: Options,
}

impl RustDocMarkdownFlavourDescriptor {
    fn new(
        context: PsiNode<RsNode>,
        uri: Option<String>,
        render_mode: RsDocRenderMode,
    ) -> RustDocMarkdownFlavourDescriptor {
        RustDocMarkdownFlavourDescriptor {
            context,
            uri,
            render_mode,
            gfm: Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS,
        }
    }

    fn render_html(&self, db: &RoverDb, text: &str) -> String {
        todo!()
    }
}

/// Renders fenced code blocks as highlighted HTML.
struct RsCodeFenceProvider {
    context: PsiNode<RsNode>,
    render_mode: RsDocRenderMode,
}

impl RsCodeFenceProvider {
    fn new(context: PsiNode<RsNode>, render_mode: RsDocRenderMode) -> RsCodeFenceProvider {
        RsCodeFenceProvider {
            context,
            render_mode,
        }
    }

    /// Appends the HTML of the code fence spanning `node` in `text` to `out`.
    fn process_node(&self, db: &RoverDb, out: &mut String, text: &str, node: Range<usize>) {
        todo!()
    }

    fn convert_to_html_with_highlighting(&self, db: &RoverDb, code_text: &str) -> String {
        todo!()
    }

    fn dim_colors(html: &str, default_background: Rgb) -> String {
        todo!()
    }

    fn is_color_scheme_dark(default_background: Rgb) -> bool {
        todo!()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsDocRenderMode {
    QuickDocPopup,
    InlineDocComment,
}

fn link_is_probably_valid_rust_path(link: &str) -> bool {
    !link
        .chars()
        .any(|c| "/.#".contains(c) || c.is_whitespace())
}

fn mark_link_as_language_item_if_it_is_rust_path(link: &str) -> String {
    if link_is_probably_valid_rust_path(link) {
        format!("{PSI_ELEMENT_PROTOCOL}{link}")
    } else {
        link.to_owned()
    }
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
        todo!()
    }

    /// The render info of the reference link whose label spans `label` and whose text spans
    /// `link_text` in `text`, or `None` if the link is not a valid reference.
    pub fn get_render_info(
        &self,
        text: &str,
        label: Range<usize>,
        link_text: Option<Range<usize>>,
    ) -> Option<RenderInfo> {
        todo!()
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
        todo!()
    }
}
