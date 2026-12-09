//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsDocHighlightingAnnotator.kt

use rover_base::colors::RsColor;
use rover_core::doc::psi::{RsDocCodeFence, RsDocLink};
use rover_core::injected::rs_doctest_language_injector::RsDoctestLanguageInjectorRsDocCodeFenceExt;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::CfgUtilsExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode};

use crate::annotator::annotator_base::AnnotatorBase;
use crate::framework::annotator::{AnnotationHolder, HighlightSeverity};

/// Highlights code, emphasis, headings and links in documentation comments.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsDocHighlightingAnnotator;

impl AnnotatorBase for RsDocHighlightingAnnotator {
    const NAME: &'static str = "RsDocHighlightingAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        if holder.is_batch_mode() {
            return;
        }
        let Some(color) = doc_color(db, element) else {
            return;
        };

        let enabled_by_cfg = match element {
            SyntaxElement::Node(node) => psi(node.clone()).is_enabled_by_cfg(db),
            SyntaxElement::Token(token) => token
                .parent()
                .is_none_or(|parent| psi(parent).is_enabled_by_cfg(db)),
        };
        if !enabled_by_cfg {
            return;
        }

        holder
            .new_silent_annotation(HighlightSeverity::Information)
            .range(element.text_range())
            .text_attributes(color)
            .create();
    }
}

fn psi(node: SyntaxNode) -> PsiNode<RsNode> {
    PsiNode::new(RsNode::from(node))
}

fn doc_color(db: &RoverDb, element: &SyntaxElement) -> Option<RsColor> {
    match element {
        SyntaxElement::Token(token) => {
            if token.kind() != SyntaxKind::DOC_DATA.raw() {
                return None;
            }
            let parent = token.parent()?;
            match SyntaxKind::from_raw(parent.kind())? {
                SyntaxKind::DOC_CODE_FENCE => {
                    // Don't highlight code fences with language injections - otherwise our annotations
                    // interfere with injected highlighting
                    let fence = RsDocCodeFence::cast(parent)?;
                    (!is_doctest_injected(db, &fence)).then_some(RsColor::DocCode)
                }
                SyntaxKind::DOC_CODE_FENCE_START_END | SyntaxKind::DOC_CODE_FENCE_LANG => {
                    Some(RsColor::DocCode)
                }
                SyntaxKind::DOC_CODE_SPAN => {
                    let in_link = psi(parent).ancestor_or_self::<RsDocLink>(db).is_some();
                    (!in_link).then_some(RsColor::DocCode)
                }
                SyntaxKind::DOC_CODE_BLOCK => Some(RsColor::DocCode),
                _ => None,
            }
        }
        SyntaxElement::Node(node) => match SyntaxKind::from_raw(node.kind())? {
            SyntaxKind::DOC_EMPHASIS => Some(RsColor::DocEmphasis),
            SyntaxKind::DOC_STRONG => Some(RsColor::DocStrong),
            SyntaxKind::DOC_ATX_HEADING => Some(RsColor::DocHeading),
            _ => {
                let is_link = RsDocLink::can_cast(node.kind());
                let has_gap = node.descendants_with_tokens().skip(1).any(|descendant| {
                    descendant
                        .as_token()
                        .is_some_and(|token| token.kind() == SyntaxKind::DOC_GAP.raw())
                });
                (is_link && !has_gap).then_some(RsColor::DocLink)
            }
        },
    }
}

fn is_doctest_injected(db: &RoverDb, fence: &RsDocCodeFence) -> bool {
    fence.doctest_info(db).is_some()
}
