//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/doc/psi/impl/Psi.kt

use std::fmt;

use rover_db::RoverDb;
use rover_syntax::ast_traits::{AstNode, AstToken};
use rover_syntax::doc_syntax::{RsDocCommentElementType, RsDocKind};
use rover_syntax::escapes::SimpleMultiLineTextEscaper;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::parser::{parse_doc_link_path, parse_file_with_origin};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken, TreeOrigin};
use rover_syntax::token_type::RS_DOC_COMMENTS;

use crate::doc::psi::impl_::rs_doc_comment_impl::RsDocCommentImpl;
use crate::psi::element::{PsiElement, PsiNode, RsElement, RsNode};
use crate::psi::ext::PsiElementSyntaxElementExt;

/// The base of the doc comment elements that live inside a [`RsDocCommentImpl`]: the nodes
/// built from the Markdown tree of the comment.
pub trait RsDocElementImpl: AstNode {
    fn not_null_child<T>(&self, child: Option<T>) -> T {
        child.unwrap_or_else(|| {
            let parent = AstNode::syntax(self)
                .parent()
                .map(|parent| parent.text())
                .unwrap_or_default();
            panic!("{} parent={}", AstNode::syntax(self).text(), parent)
        })
    }

    fn containing_doc(&self) -> RsDocCommentImpl {
        AstNode::syntax(self)
            .ancestors()
            .skip(1)
            .find_map(RsDocCommentImpl::cast)
            .unwrap_or_else(|| {
                panic!(
                    "RsDocElement cannot leave outside of the doc comment! `{}`",
                    AstNode::syntax(self).text()
                )
            })
    }

    /// The text of the element without whitespace and comment decoration.
    fn markdown_value(&self) -> String {
        let mut value = String::new();
        let skipped = [SyntaxKind::WHITE_SPACE.raw(), SyntaxKind::DOC_GAP.raw()];
        for token in AstNode::syntax(self)
            .descendants_with_tokens()
            .filter_map(|element| element.into_token())
        {
            if !skipped.contains(&token.kind()) {
                value.push_str(token.text());
            }
        }
        value
    }
}

fn child_of_type<T: AstNode>(syntax: &SyntaxNode) -> Option<T> {
    syntax.children().find_map(T::cast)
}

macro_rules! doc_element_impl {
    ($($name:ident = $kind:ident,)+) => {
        $(
            #[derive(Debug, Clone, PartialEq, Eq, Hash)]
            pub struct $name(SyntaxNode);

            impl AstNode for $name {
                fn can_cast(kind: RawSyntaxKind) -> bool {
                    kind == SyntaxKind::$kind.raw()
                }

                fn cast(syntax: SyntaxNode) -> Option<$name> {
                    $name::can_cast(syntax.kind()).then_some($name(syntax))
                }

                fn syntax(&self) -> &SyntaxNode {
                    &self.0
                }
            }

            impl PsiElement for $name {
                fn psi(&self) -> PsiNode<RsNode> {
                    PsiNode::new(RsNode::from(self.0.clone()))
                }
            }

            impl RsElement for $name {}

            impl RsDocElementImpl for $name {}

            impl fmt::Display for $name {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    write!(f, concat!(stringify!($name), "(", stringify!($kind), ")"))
                }
            }
        )+
    };
}

doc_element_impl! {
    RsDocAtxHeadingImpl = DOC_ATX_HEADING,
    RsDocSetextHeadingImpl = DOC_SETEXT_HEADING,
    RsDocEmphasisImpl = DOC_EMPHASIS,
    RsDocStrongImpl = DOC_STRONG,
    RsDocCodeSpanImpl = DOC_CODE_SPAN,
    RsDocAutoLinkImpl = DOC_AUTO_LINK,
    RsDocInlineLinkImpl = DOC_INLINE_LINK,
    RsDocLinkReferenceShortImpl = DOC_SHORT_REFERENCE_LINK,
    RsDocLinkReferenceFullImpl = DOC_FULL_REFERENCE_LINK,
    RsDocLinkDefinitionImpl = DOC_LINK_DEFINITION,
    RsDocLinkTextImpl = DOC_LINK_TEXT,
    RsDocLinkLabelImpl = DOC_LINK_LABEL,
    RsDocLinkTitleImpl = DOC_LINK_TITLE,
    RsDocLinkDestinationImpl = DOC_LINK_DESTINATION,
    RsDocCodeFenceImpl = DOC_CODE_FENCE,
    RsDocCodeBlockImpl = DOC_CODE_BLOCK,
    RsDocHtmlBlockImpl = DOC_HTML_BLOCK,
    RsDocCodeFenceStartEndImpl = DOC_CODE_FENCE_START_END,
    RsDocCodeFenceLangImpl = DOC_CODE_FENCE_LANG,
}

/// A piece of comment decoration (like `///`) between the Markdown contents of a doc comment.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsDocGapImpl(SyntaxToken);

impl AstToken for RsDocGapImpl {
    fn can_cast(kind: RawSyntaxKind) -> bool {
        kind == SyntaxKind::DOC_GAP.raw()
    }

    fn cast(syntax: SyntaxToken) -> Option<RsDocGapImpl> {
        RsDocGapImpl::can_cast(syntax.kind()).then_some(RsDocGapImpl(syntax))
    }

    fn syntax(&self) -> &SyntaxToken {
        &self.0
    }
}

impl RsDocGapImpl {
    pub fn token_type(&self) -> SyntaxKind {
        SyntaxKind::DOC_GAP
    }
}

impl fmt::Display for RsDocGapImpl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RsDocGapImpl(DOC_GAP)")
    }
}

impl RsDocInlineLinkImpl {
    pub fn link_text(&self) -> RsDocLinkTextImpl {
        self.not_null_child(child_of_type(&self.0))
    }

    pub fn link_destination(&self) -> RsDocLinkDestinationImpl {
        self.not_null_child(child_of_type(&self.0))
    }
}

impl RsDocLinkReferenceShortImpl {
    pub fn link_label(&self) -> RsDocLinkLabelImpl {
        self.not_null_child(child_of_type(&self.0))
    }
}

impl RsDocLinkReferenceFullImpl {
    pub fn link_text(&self) -> RsDocLinkTextImpl {
        self.not_null_child(child_of_type(&self.0))
    }

    pub fn link_label(&self) -> RsDocLinkLabelImpl {
        self.not_null_child(child_of_type(&self.0))
    }
}

impl RsDocLinkDefinitionImpl {
    pub fn link_label(&self) -> RsDocLinkLabelImpl {
        self.not_null_child(child_of_type(&self.0))
    }

    pub fn link_destination(&self) -> RsDocLinkDestinationImpl {
        self.not_null_child(child_of_type(&self.0))
    }
}

impl RsDocCodeFenceImpl {
    pub fn is_valid_host(&self) -> bool {
        true
    }

    pub fn start(&self) -> RsDocCodeFenceStartEndImpl {
        self.not_null_child(child_of_type(&self.0))
    }

    pub fn end(&self) -> Option<RsDocCodeFenceStartEndImpl> {
        self.0
            .children()
            .filter_map(RsDocCodeFenceStartEndImpl::cast)
            .nth(1)
    }

    pub fn lang(&self) -> Option<RsDocCodeFenceLangImpl> {
        child_of_type(&self.0)
    }

    /// Handles changes in the PSI injected into the comment (see `RsDoctestLanguageInjector`).
    /// It is not used on typing, only on direct PSI changes (performed by intentions and quick
    /// fixes).
    ///
    /// Each line of a doc comment should start with a prefix (see `RsDocKind::infix`), like
    /// `///`. But if some intention inserts a newline to PSI, there is no such prefix after
    /// that newline. This ensures that every comment line starts with an appropriate prefix.
    pub fn update_text(&self, _db: &RoverDb, text: &str) -> RsDocCodeFenceImpl {
        let doc_kind = RsDocKind::of(self.containing_doc().token_type())
            .expect("invariant: a doc comment has a doc kind");
        let infix = doc_kind.infix();
        let this = SyntaxElement::from(self.0.clone());

        let prev_sibling = this.get_prev_non_whitespace_sibling();

        let mut new_text = String::new();

        if let Some(prev_sibling) = &prev_sibling
            && prev_sibling.text() != doc_kind.prefix()
        {
            new_text.push_str(doc_kind.prefix());

            match prev_sibling.prev_sibling_or_token() {
                Some(SyntaxElement::Token(whitespace))
                    if whitespace.kind() == SyntaxKind::WHITE_SPACE.raw() =>
                {
                    new_text.push_str(whitespace.text());
                }
                _ => new_text.push('\n'),
            }
        }

        new_text.push_str(infix);

        if let Some(prev_sibling) = &prev_sibling
            && let Some(next) = prev_sibling.next_sibling_or_token()
            && next != this
        {
            new_text.push_str(&next.text());
        }

        let mut prev_indent = "";
        let mut index = 0;
        while index < text.len() {
            let Some(line_break) = text[index..].find('\n').map(|offset| index + offset) else {
                new_text.push_str(&text[index..]);
                break;
            };
            let next_line_start = line_break + 1;
            new_text.push_str(&text[index..next_line_start]);
            index = next_line_start;

            let first_non_whitespace = text[next_line_start..]
                .find(|c| c != ' ' && c != '\t')
                .map_or(text.len(), |offset| next_line_start + offset);
            if first_non_whitespace == text.len() {
                continue;
            }
            let rest = &text[first_non_whitespace..];
            let is_start_correct =
                rest.starts_with(infix) || doc_kind.is_block() && rest.starts_with("*/");
            if is_start_correct {
                prev_indent = &text[next_line_start..first_non_whitespace];
            } else {
                new_text.push_str(prev_indent);
                new_text.push_str(infix);
                new_text.push(' ');
            }
        }

        if doc_kind.is_block() && !new_text.ends_with("*/") {
            new_text.push_str("\n*/");
        }

        let root = parse_file_with_origin(&new_text, TreeOrigin::synthetic()).syntax_node();
        root.descendants_with_tokens()
            .filter_map(SyntaxElement::into_token)
            .filter(|token| RS_DOC_COMMENTS.contains(token.kind()))
            .find_map(|token| {
                let kind = SyntaxKind::from_raw(token.kind())?;
                let contents = RsDocCommentElementType::do_parse_contents(
                    kind,
                    token.text(),
                    &parse_doc_link_path,
                )?;
                SyntaxNode::new_detached(contents)
                    .descendants()
                    .find_map(RsDocCodeFenceImpl::cast)
            })
            .unwrap_or_else(|| panic!("{new_text}"))
    }

    pub fn create_literal_text_escaper(&self) -> SimpleMultiLineTextEscaper {
        SimpleMultiLineTextEscaper
    }
}
