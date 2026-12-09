//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirSpan.kt

use crate::psi::element::{PsiNode, RsNode};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MirSpan {
    Full(PsiNode<RsNode>),
    Start(PsiNode<RsNode>),
    EndPoint(PsiNode<RsNode>),
    End(PsiNode<RsNode>),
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
    pub fn reference(&self) -> Option<&PsiNode<RsNode>> {
        match self {
            MirSpan::Full(reference)
            | MirSpan::Start(reference)
            | MirSpan::EndPoint(reference)
            | MirSpan::End(reference) => Some(reference),
            MirSpan::Fake => None,
        }
    }
}
