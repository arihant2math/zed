//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsDoctestAnnotator.kt

use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::framework::annotator::AnnotationHolder;

/// Adds the background of injected code to the ranges of doctests, the full range inside
/// the backticks of a code fence (the injections themselves skip the first character of each
/// line and empty lines).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsDoctestAnnotator;

impl AnnotatorBase for RsDoctestAnnotator {
    const NAME: &'static str = "RsDoctestAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        todo!()
    }
}
