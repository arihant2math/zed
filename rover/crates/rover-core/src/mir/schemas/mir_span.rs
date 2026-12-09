//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirSpan.kt

use std::ops::Deref;

use rover_base::text::TextRange;
use rover_syntax::red::SyntaxToken;

use crate::psi::element::{PsiNode, RsNode};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MirSpan {
    Full(MirSpanReference),
    Start(MirSpanReference),
    EndPoint(MirSpanReference),
    End(MirSpanReference),
    Fake,
}

impl MirSpan {
    pub fn end(&self) -> MirSpan {
        match self {
            MirSpan::End(_) | MirSpan::Fake => self.clone(),
            MirSpan::Full(reference) | MirSpan::Start(reference) | MirSpan::EndPoint(reference) => {
                MirSpan::End(reference.clone())
            }
        }
    }

    pub fn end_point(&self) -> MirSpan {
        match self {
            MirSpan::EndPoint(_) | MirSpan::Fake => self.clone(),
            MirSpan::Full(reference) | MirSpan::Start(reference) | MirSpan::End(reference) => {
                MirSpan::EndPoint(reference.clone())
            }
        }
    }

    /// The element the span points into; `None` for [`MirSpan::Fake`], which has no reference.
    pub fn reference(&self) -> Option<&MirSpanReference> {
        match self {
            MirSpan::Full(reference)
            | MirSpan::Start(reference)
            | MirSpan::EndPoint(reference)
            | MirSpan::End(reference) => Some(reference),
            MirSpan::Fake => None,
        }
    }
}

/// The element a [`MirSpan`] refers to: a node, or a leaf token like the `match` keyword.
///
/// Dereferences to the node itself, or to the parent of the token.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MirSpanReference {
    Node(PsiNode<RsNode>),
    Token {
        parent: PsiNode<RsNode>,
        range: TextRange,
    },
}

impl MirSpanReference {
    pub fn token(token: &SyntaxToken) -> MirSpanReference {
        let parent = token
            .parent()
            .expect("invariant: a syntax token always has a parent");
        MirSpanReference::Token {
            parent: PsiNode::new(RsNode::from(parent)),
            range: token.text_range(),
        }
    }

    /// The referenced node; `None` for a token, which is not a PSI element of its own.
    pub fn node(&self) -> Option<&PsiNode<RsNode>> {
        match self {
            MirSpanReference::Node(node) => Some(node),
            MirSpanReference::Token { .. } => None,
        }
    }

    pub fn text_range(&self) -> TextRange {
        match self {
            MirSpanReference::Node(node) => node.text_range(),
            MirSpanReference::Token { range, .. } => *range,
        }
    }
}

impl Deref for MirSpanReference {
    type Target = PsiNode<RsNode>;

    fn deref(&self) -> &PsiNode<RsNode> {
        match self {
            MirSpanReference::Node(node) => node,
            MirSpanReference::Token { parent, .. } => parent,
        }
    }
}

impl From<PsiNode<RsNode>> for MirSpanReference {
    fn from(node: PsiNode<RsNode>) -> MirSpanReference {
        MirSpanReference::Node(node)
    }
}
