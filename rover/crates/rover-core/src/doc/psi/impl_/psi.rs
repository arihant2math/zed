//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/doc/psi/impl/Psi.kt

use std::fmt;

use rover_db::RoverDb;
use rover_syntax::ast_traits::{AstNode, AstToken};
use rover_syntax::escapes::SimpleMultiLineTextEscaper;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::{SyntaxNode, SyntaxToken};

use crate::doc::psi::impl_::rs_doc_comment_impl::RsDocCommentImpl;
use crate::psi::element::{PsiElement, PsiNode, RsElement, RsNode};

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
    pub fn update_text(&self, db: &RoverDb, text: &str) -> RsDocCodeFenceImpl {
        let _ = (db, text);
        todo!()
    }

    pub fn create_literal_text_escaper(&self) -> SimpleMultiLineTextEscaper {
        SimpleMultiLineTextEscaper
    }
}
