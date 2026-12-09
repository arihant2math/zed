//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsDocHighlightingAnnotator.kt

use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::framework::annotator::AnnotationHolder;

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
        todo!()
    }
}
