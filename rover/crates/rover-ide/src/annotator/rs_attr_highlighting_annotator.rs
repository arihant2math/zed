//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsAttrHighlightingAnnotator.kt

use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::framework::annotator::AnnotationHolder;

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
        todo!()
    }
}
