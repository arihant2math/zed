//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsHighlightingMutableAnnotator.kt

use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::framework::annotator::{AnnotationHolder, HighlightSeverity};

const MUTABLE_HIGHLIGHTING: HighlightSeverity = HighlightSeverity::Information;

/// Highlights mutable bindings, parameters and `self` parameters, at their declarations and at
/// paths resolving to them.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsHighlightingMutableAnnotator;

impl AnnotatorBase for RsHighlightingMutableAnnotator {
    const NAME: &'static str = "RsHighlightingMutableAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        todo!()
    }
}
