//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/doc/psi/RsDocElementTypes.kt

use crate::generated::SyntaxKind;

/// The intellij-markdown element types the doc comment tree is built from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MarkdownElementType {
    AtxHeading,
    SetextHeading,
    Emph,
    Strong,
    CodeSpan,
    AutoLink,
    InlineLink,
    ShortReferenceLink,
    FullReferenceLink,
    LinkDefinition,
    LinkText,
    LinkLabel,
    LinkTitle,
    LinkDestination,
    CodeFence,
    CodeBlock,
    HtmlBlock,
    CodeFenceStart,
    CodeFenceEnd,
    FenceLang,
}

pub struct RsDocElementTypes;

impl RsDocElementTypes {
    pub const DOC_DATA: SyntaxKind = SyntaxKind::DOC_DATA;
    pub const DOC_GAP: SyntaxKind = SyntaxKind::DOC_GAP;

    pub const DOC_ATX_HEADING: SyntaxKind = SyntaxKind::DOC_ATX_HEADING;
    pub const DOC_SETEXT_HEADING: SyntaxKind = SyntaxKind::DOC_SETEXT_HEADING;

    pub const DOC_EMPHASIS: SyntaxKind = SyntaxKind::DOC_EMPHASIS;
    pub const DOC_STRONG: SyntaxKind = SyntaxKind::DOC_STRONG;
    pub const DOC_CODE_SPAN: SyntaxKind = SyntaxKind::DOC_CODE_SPAN;

    pub const DOC_AUTO_LINK: SyntaxKind = SyntaxKind::DOC_AUTO_LINK;
    pub const DOC_INLINE_LINK: SyntaxKind = SyntaxKind::DOC_INLINE_LINK;
    pub const DOC_SHORT_REFERENCE_LINK: SyntaxKind = SyntaxKind::DOC_SHORT_REFERENCE_LINK;
    pub const DOC_FULL_REFERENCE_LINK: SyntaxKind = SyntaxKind::DOC_FULL_REFERENCE_LINK;
    pub const DOC_LINK_DEFINITION: SyntaxKind = SyntaxKind::DOC_LINK_DEFINITION;

    pub const DOC_LINK_TEXT: SyntaxKind = SyntaxKind::DOC_LINK_TEXT;
    pub const DOC_LINK_LABEL: SyntaxKind = SyntaxKind::DOC_LINK_LABEL;
    pub const DOC_LINK_TITLE: SyntaxKind = SyntaxKind::DOC_LINK_TITLE;
    pub const DOC_LINK_DESTINATION: SyntaxKind = SyntaxKind::DOC_LINK_DESTINATION;

    pub const DOC_CODE_FENCE: SyntaxKind = SyntaxKind::DOC_CODE_FENCE;
    pub const DOC_CODE_BLOCK: SyntaxKind = SyntaxKind::DOC_CODE_BLOCK;
    pub const DOC_HTML_BLOCK: SyntaxKind = SyntaxKind::DOC_HTML_BLOCK;

    pub const DOC_CODE_FENCE_START_END: SyntaxKind = SyntaxKind::DOC_CODE_FENCE_START_END;
    pub const DOC_CODE_FENCE_LANG: SyntaxKind = SyntaxKind::DOC_CODE_FENCE_LANG;

    /// The doc element type of a Markdown node. Markdown nodes without a counterpart (like
    /// paragraphs) are mostly useless for Rust and just increase the tree depth, so the
    /// Markdown parser doesn't materialize them at all.
    pub fn map_markdown_to_rust(type_: MarkdownElementType) -> SyntaxKind {
        match type_ {
            MarkdownElementType::AtxHeading => Self::DOC_ATX_HEADING,
            MarkdownElementType::SetextHeading => Self::DOC_SETEXT_HEADING,
            MarkdownElementType::Emph => Self::DOC_EMPHASIS,
            MarkdownElementType::Strong => Self::DOC_STRONG,
            MarkdownElementType::CodeSpan => Self::DOC_CODE_SPAN,
            MarkdownElementType::AutoLink => Self::DOC_AUTO_LINK,
            MarkdownElementType::InlineLink => Self::DOC_INLINE_LINK,
            MarkdownElementType::ShortReferenceLink => Self::DOC_SHORT_REFERENCE_LINK,
            MarkdownElementType::FullReferenceLink => Self::DOC_FULL_REFERENCE_LINK,
            MarkdownElementType::LinkDefinition => Self::DOC_LINK_DEFINITION,
            MarkdownElementType::LinkText => Self::DOC_LINK_TEXT,
            MarkdownElementType::LinkLabel => Self::DOC_LINK_LABEL,
            MarkdownElementType::LinkTitle => Self::DOC_LINK_TITLE,
            MarkdownElementType::LinkDestination => Self::DOC_LINK_DESTINATION,
            MarkdownElementType::CodeFence => Self::DOC_CODE_FENCE,
            MarkdownElementType::CodeBlock => Self::DOC_CODE_BLOCK,
            MarkdownElementType::HtmlBlock => Self::DOC_HTML_BLOCK,
            MarkdownElementType::CodeFenceStart | MarkdownElementType::CodeFenceEnd => {
                Self::DOC_CODE_FENCE_START_END
            }
            MarkdownElementType::FenceLang => Self::DOC_CODE_FENCE_LANG,
        }
    }
}
