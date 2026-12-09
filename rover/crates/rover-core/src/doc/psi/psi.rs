//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/doc/psi/Psi.kt

use std::hash::{Hash, Hasher};

use rover_db::RoverDb;
use rover_syntax::ast_traits::{AstNode, AstToken};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::PsiLanguageInjectionHost;
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::{SyntaxNode, SyntaxToken};

use crate::doc::psi::rs_doc_comment::RsDocComment;
use crate::psi::element::{FromPsiNode, PsiElement, PsiNode, RsElement, RsNode};

pub trait RsDocElement: RsElement {
    fn containing_doc(&self, db: &RoverDb) -> PsiNode<RsDocComment>;

    fn markdown_value(&self, db: &RoverDb) -> String;
}

/// Platform marker disabling the builtin background highlighting of injections in a host.
pub trait InjectionBackgroundSuppressor {}

macro_rules! doc_nodes {
    ($($(#[$meta:meta])* $name:ident = $kind:ident;)+) => {
        $(
            $(#[$meta])*
            #[derive(Debug, Clone, PartialEq, Eq, Hash)]
            pub struct $name(SyntaxNode);

            impl AstNode for $name {
                fn can_cast(kind: RawSyntaxKind) -> bool {
                    kind == SyntaxKind::$kind.raw()
                }

                fn cast(syntax: SyntaxNode) -> Option<$name> {
                    $name::can_cast(syntax.kind()).then(|| $name(syntax))
                }

                fn syntax(&self) -> &SyntaxNode {
                    &self.0
                }
            }

            impl RsDocElement for PsiNode<$name> {
                fn containing_doc(&self, db: &RoverDb) -> PsiNode<RsDocComment> {
                    containing_doc(db, self)
                }

                fn markdown_value(&self, db: &RoverDb) -> String {
                    markdown_value(db, self)
                }
            }
        )+
    };
}

macro_rules! doc_enums {
    ($($(#[$meta:meta])* $name:ident { $($variant:ident($node:ident),)+ })+) => {
        $(
            $(#[$meta])*
            #[derive(Debug, Clone)]
            pub enum $name {
                $($variant(PsiNode<$node>),)+
            }

            impl $name {
                pub fn can_cast(kind: RawSyntaxKind) -> bool {
                    $($node::can_cast(kind))||+
                }

                pub fn node_key(&self) -> NodeKey {
                    match self {
                        $($name::$variant(node) => node.node_key(),)+
                    }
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

            impl RsDocElement for $name {
                fn containing_doc(&self, db: &RoverDb) -> PsiNode<RsDocComment> {
                    containing_doc(db, self)
                }

                fn markdown_value(&self, db: &RoverDb) -> String {
                    markdown_value(db, self)
                }
            }

            impl FromPsiNode for $name {
                fn from_psi_node(node: PsiNode<RsNode>) -> Option<$name> {
                    $(
                        if let Some(node) = node.cast::<$node>() {
                            return Some($name::$variant(node));
                        }
                    )+
                    None
                }
            }

            $(
                impl From<PsiNode<$node>> for $name {
                    fn from(node: PsiNode<$node>) -> $name {
                        $name::$variant(node)
                    }
                }
            )+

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
        )+
    };
}

doc_nodes! {
    /// A [markdown ATX headings](https://spec.commonmark.org/0.29/#atx-heading)
    /// ```text
    /// /// # Header 1
    /// /// ## Header 2
    /// /// ### Header 3
    /// /// #### Header 4
    /// /// ##### Header 5
    /// /// ###### Header 6
    /// ```
    RsDocAtxHeading = DOC_ATX_HEADING;

    /// A [markdown Setext headings](https://spec.commonmark.org/0.29/#setext-heading)
    /// ```text
    /// /// Header 1
    /// /// ========
    /// ///
    /// /// Header 2
    /// /// --------
    /// ```
    RsDocSetextHeading = DOC_SETEXT_HEADING;

    /// `*an emphasis span*` or `_an emphasis span_`
    RsDocEmphasis = DOC_EMPHASIS;

    /// `**a strong span**` or `__a strong span__`
    RsDocStrong = DOC_STRONG;

    /// `` `a code span` ``
    RsDocCodeSpan = DOC_CODE_SPAN;

    /// `<http://example.com>`
    RsDocAutoLink = DOC_AUTO_LINK;

    /// ```text
    /// /// [link text](link_destination)
    /// /// [link text](link_destination "link title")
    /// ```
    RsDocInlineLink = DOC_INLINE_LINK;

    /// ```text
    /// /// [link label]
    /// ```
    ///
    /// Then, the link should be defined with [`RsDocLinkDefinition`].
    RsDocLinkReferenceShort = DOC_SHORT_REFERENCE_LINK;

    /// ```text
    /// /// [link text][link label]
    /// ```
    ///
    /// Then, the link should be defined with [`RsDocLinkDefinition`] (identified by the link
    /// label).
    RsDocLinkReferenceFull = DOC_FULL_REFERENCE_LINK;

    /// ```text
    /// /// [link label]: link_destination
    /// ```
    RsDocLinkDefinition = DOC_LINK_DEFINITION;

    /// A `[LINK TEXT]` part of such links:
    /// ```text
    /// /// [LINK TEXT](link_destination)
    /// /// [LINK TEXT][link label]
    /// ```
    /// Includes brackets (`[`, `]`).
    /// A child of [`RsDocInlineLink`] or [`RsDocLinkReferenceFull`].
    RsDocLinkText = DOC_LINK_TEXT;

    /// A `[LINK LABEL]` part in these contexts:
    /// ```text
    /// /// [LINK LABEL]
    /// /// [link text][LINK LABEL]
    /// /// [LINK LABEL]: link_destination
    /// ```
    ///
    /// A link label is used to match *a link reference* with *a link definition*.
    ///
    /// A child of [`RsDocLinkReferenceShort`], [`RsDocLinkReferenceFull`] or
    /// [`RsDocLinkDefinition`].
    RsDocLinkLabel = DOC_LINK_LABEL;

    /// A `LINK TITLE` (with quotes and parentheses) part in these contexts:
    /// ```text
    /// /// [inline link](http://example.com "LINK TITLE")
    /// /// [inline link](http://example.com 'LINK TITLE')
    /// /// [inline link](http://example.com (LINK TITLE))
    /// ```
    ///
    /// A child of [`RsDocInlineLink`].
    RsDocLinkTitle = DOC_LINK_TITLE;

    /// A `LINK DESTINATION` part in these contexts:
    /// ```text
    /// /// [link text](LINK DESTINATION)
    /// /// [link label]: LINK DESTINATION
    /// ```
    ///
    /// A child of [`RsDocInlineLink`] or [`RsDocLinkDefinition`].
    RsDocLinkDestination = DOC_LINK_DESTINATION;

    /// A [markdown code fence](https://spec.commonmark.org/0.29/#fenced-code-blocks).
    ///
    /// Provides specific behavior for language injections (see `RsDoctestLanguageInjector`).
    ///
    /// [`InjectionBackgroundSuppressor`] is used to disable builtin background highlighting
    /// for injection. Such background is created manually by `RsDoctestAnnotator`.
    RsDocCodeFence = DOC_CODE_FENCE;

    RsDocCodeBlock = DOC_CODE_BLOCK;

    /// See [markdown HTML blocks](https://spec.commonmark.org/0.29/#html-blocks)
    RsDocHtmlBlock = DOC_HTML_BLOCK;

    /// Leading and trailing backtick or tilda sequences of [`RsDocCodeFence`].
    ///
    /// ````text
    /// /// ```
    /// ///  ^ this
    /// /// ```
    ///      ^ and this
    /// ````
    RsDocCodeFenceStartEnd = DOC_CODE_FENCE_START_END;

    /// A child of [`RsDocCodeFence`].
    ///
    /// ````text
    /// /// ```rust, should_panic, edition2018
    ///        ~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~ this text
    /// ````
    RsDocCodeFenceLang = DOC_CODE_FENCE_LANG;
}

doc_enums! {
    /// [`RsDocAtxHeading`] or [`RsDocSetextHeading`]
    RsDocHeading {
        Atx(RsDocAtxHeading),
        Setext(RsDocSetextHeading),
    }

    RsDocLink {
        Inline(RsDocInlineLink),
        ReferenceShort(RsDocLinkReferenceShort),
        ReferenceFull(RsDocLinkReferenceFull),
        Definition(RsDocLinkDefinition),
    }

    /// The elements an `RsPath` of a doc link can be a child of.
    RsDocPathLinkParent {
        LinkReferenceShort(RsDocLinkReferenceShort),
        LinkDestination(RsDocLinkDestination),
    }
}

/// A skipped `///`, `//!` or `*` (or other kind of documentation comment decorations)
/// is treated as a comment leaf in the markdown tree.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsDocGap(SyntaxToken);

impl AstToken for RsDocGap {
    fn can_cast(kind: RawSyntaxKind) -> bool {
        kind == SyntaxKind::DOC_GAP.raw()
    }

    fn cast(syntax: SyntaxToken) -> Option<RsDocGap> {
        RsDocGap::can_cast(syntax.kind()).then(|| RsDocGap(syntax))
    }

    fn syntax(&self) -> &SyntaxToken {
        &self.0
    }
}

pub trait RsDocInlineLinkExt {
    fn link_text(&self, db: &RoverDb) -> PsiNode<RsDocLinkText>;

    fn link_destination(&self, db: &RoverDb) -> PsiNode<RsDocLinkDestination>;
}

impl RsDocInlineLinkExt for PsiNode<RsDocInlineLink> {
    fn link_text(&self, db: &RoverDb) -> PsiNode<RsDocLinkText> {
        required_child(db, self)
    }

    fn link_destination(&self, db: &RoverDb) -> PsiNode<RsDocLinkDestination> {
        required_child(db, self)
    }
}

pub trait RsDocLinkReferenceShortExt {
    fn link_label(&self, db: &RoverDb) -> PsiNode<RsDocLinkLabel>;
}

impl RsDocLinkReferenceShortExt for PsiNode<RsDocLinkReferenceShort> {
    fn link_label(&self, db: &RoverDb) -> PsiNode<RsDocLinkLabel> {
        required_child(db, self)
    }
}

pub trait RsDocLinkReferenceFullExt {
    fn link_text(&self, db: &RoverDb) -> PsiNode<RsDocLinkText>;

    fn link_label(&self, db: &RoverDb) -> PsiNode<RsDocLinkLabel>;
}

impl RsDocLinkReferenceFullExt for PsiNode<RsDocLinkReferenceFull> {
    fn link_text(&self, db: &RoverDb) -> PsiNode<RsDocLinkText> {
        required_child(db, self)
    }

    fn link_label(&self, db: &RoverDb) -> PsiNode<RsDocLinkLabel> {
        required_child(db, self)
    }
}

pub trait RsDocLinkDefinitionExt {
    fn link_label(&self, db: &RoverDb) -> PsiNode<RsDocLinkLabel>;

    fn link_destination(&self, db: &RoverDb) -> PsiNode<RsDocLinkDestination>;
}

impl RsDocLinkDefinitionExt for PsiNode<RsDocLinkDefinition> {
    fn link_label(&self, db: &RoverDb) -> PsiNode<RsDocLinkLabel> {
        required_child(db, self)
    }

    fn link_destination(&self, db: &RoverDb) -> PsiNode<RsDocLinkDestination> {
        required_child(db, self)
    }
}

impl PsiLanguageInjectionHost for RsDocCodeFence {}

impl InjectionBackgroundSuppressor for RsDocCodeFence {}

pub trait RsDocCodeFenceExt {
    fn start(&self, db: &RoverDb) -> PsiNode<RsDocCodeFenceStartEnd>;

    fn end(&self, db: &RoverDb) -> Option<PsiNode<RsDocCodeFenceStartEnd>>;

    fn lang(&self, db: &RoverDb) -> Option<PsiNode<RsDocCodeFenceLang>>;
}

impl RsDocCodeFenceExt for PsiNode<RsDocCodeFence> {
    fn start(&self, db: &RoverDb) -> PsiNode<RsDocCodeFenceStartEnd> {
        required_child(db, self)
    }

    fn end(&self, db: &RoverDb) -> Option<PsiNode<RsDocCodeFenceStartEnd>> {
        self.children_of_type(db).into_iter().nth(1)
    }

    fn lang(&self, db: &RoverDb) -> Option<PsiNode<RsDocCodeFenceLang>> {
        self.child_of_type(db)
    }
}

fn required_child<T: FromPsiNode>(db: &RoverDb, parent: &impl PsiElement) -> T {
    parent.child_of_type(db).unwrap_or_else(|| {
        panic!(
            "invariant: `{}` lacks a required child, parent={:?}",
            parent.text(db),
            parent.parent(db).map(|it| it.text(db))
        )
    })
}

fn containing_doc(db: &RoverDb, element: &impl PsiElement) -> PsiNode<RsDocComment> {
    element.ancestor_strict(db).unwrap_or_else(|| {
        panic!(
            "invariant: RsDocElement cannot leave outside of the doc comment! `{}`",
            element.text(db)
        )
    })
}

fn markdown_value(db: &RoverDb, element: &impl PsiElement) -> String {
    let skipped = [SyntaxKind::WHITE_SPACE.raw(), SyntaxKind::DOC_GAP.raw()];
    let mut value = String::new();
    for token in element
        .syntax(db)
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
    {
        if !skipped.contains(&token.kind()) {
            value.push_str(token.text());
        }
    }
    value
}
