//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsAttrHighlightingAnnotator.kt

use rover_base::colors::RsColor;
use rover_core::psi::element::{FromPsiNode, PsiNode, RsNode};
use rover_core::psi::ext::{AnyRsAttr, CfgUtilsExt};
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::framework::annotator::{AnnotationHolder, HighlightSeverity};

/// Highlights attributes.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsAttrHighlightingAnnotator;

impl AnnotatorBase for RsAttrHighlightingAnnotator {
    const NAME: &'static str = "RsAttrHighlightingAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        if holder.is_batch_mode() {
            return;
        }
        let Some(node) = element.as_node() else {
            return;
        };
        let psi = PsiNode::new(RsNode::from(node.clone()));
        if AnyRsAttr::from_psi_node(psi.clone()).is_none() || !psi.exists_after_expansion(db) {
            return;
        }

        holder
            .new_silent_annotation(HighlightSeverity::Information)
            .range(node.text_range())
            .text_attributes(RsColor::Attribute)
            .create();
    }
}
