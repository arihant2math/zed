//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsCfgDisabledCodeAnnotator.kt

use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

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
        todo!()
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
        todo!()
    }
}
