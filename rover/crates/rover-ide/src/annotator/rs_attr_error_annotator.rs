//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsAttrErrorAnnotator.kt

use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::framework::annotator::AnnotationHolder;

/// Reports malformed and misused built-in attributes: `deprecated`, `feature`, `cfg`,
/// `cfg_attr`, `repr` and `derive` checks, attribute templates, delimiters, literal suffixes and
/// duplicated attributes.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsAttrErrorAnnotator;

impl AnnotatorBase for RsAttrErrorAnnotator {
    const NAME: &'static str = "RsAttrErrorAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        todo!()
    }
}
