//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsDoctestAnnotator.kt

use rover_core::doc::psi::RsDocCodeFence;
use rover_core::injected::rs_doctest_language_injector::RsDoctestLanguageInjectorRsDocCodeFenceExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxElement;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::framework::annotator::{AnnotationHolder, HighlightSeverity};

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
        if holder.is_batch_mode() {
            return;
        }
        let Some(fence) = element.as_node().cloned().and_then(RsDocCodeFence::cast) else {
            return;
        };
        let Some(doctest) = fence.doctest_info(db) else {
            return;
        };

        let start_offset = fence.syntax().text_range().start();
        for range in doctest.ranges_for_background_highlighting() {
            holder
                .new_silent_annotation(HighlightSeverity::Information)
                .range(range + start_offset)
                .create();
        }
    }
}
