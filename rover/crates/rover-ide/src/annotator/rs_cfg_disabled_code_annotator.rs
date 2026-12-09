//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsCfgDisabledCodeAnnotator.kt

use rover_base::bundle::RsBundle;
use rover_base::colors::RsColor;
use rover_core::psi::element::{FromPsiNode, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsAttr, AnyRsDocAndAttributeOwner, CfgUtilsRsAttrExt, RsAttrExt, RsDocAndAttributeOwnerExt,
};
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::annotator::annotation_session_ex::AnnotationSessionExAnnotationHolderExt;
use crate::annotator::annotator_base::AnnotatorBase;
use crate::framework::annotator::{AnnotationHolder, HighlightSeverity};

/// Highlights code disabled by `cfg` attributes.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsCfgDisabledCodeAnnotator;

impl RsCfgDisabledCodeAnnotator {
    pub const CONDITIONALLY_DISABLED_CODE_SEVERITY: HighlightSeverity =
        HighlightSeverity::Information;

    /// Whether `element` is an item disabled by `cfg` (outside of attribute macro bodies) or an
    /// unsatisfied `cfg_attr` of an enabled item.
    pub fn should_highlight_as_cfs_disabled(
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &AnnotationHolder,
    ) -> bool {
        let Some(crate_) = holder.current_crate(db) else {
            return false;
        };
        let Some(node) = element.as_node() else {
            return false;
        };
        let psi = PsiNode::new(RsNode::from(node.clone()));

        if let Some(owner) = AnyRsDocAndAttributeOwner::from_psi_node(psi.clone())
            && !owner
                .is_enabled_by_cfg_self_or_in_attr_proc_macro_body_with_crate(db, Some(&crate_))
        {
            return true;
        }

        let Some(attr) = AnyRsAttr::from_psi_node(psi) else {
            return false;
        };
        attr.is_disabled_cfg_attr_attribute(db, &crate_)
            && attr.owner(db).is_some_and(|owner| {
                owner
                    .is_enabled_by_cfg_self_or_in_attr_proc_macro_body_with_crate(db, Some(&crate_))
            })
    }
}

impl AnnotatorBase for RsCfgDisabledCodeAnnotator {
    const NAME: &'static str = "RsCfgDisabledCodeAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        if holder.is_batch_mode() {
            return;
        }

        if Self::should_highlight_as_cfs_disabled(db, element, holder) {
            holder
                .new_annotation(
                    Self::CONDITIONALLY_DISABLED_CODE_SEVERITY,
                    RsBundle::message("text.conditionally.disabled.code", &[]),
                )
                .range(element.text_range())
                .text_attributes(RsColor::CfgDisabledCode)
                .create();
        }
    }
}
