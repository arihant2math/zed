//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/format/RsFormatMacroAnnotator.kt

use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFormatMacroArg, RsMacro, RsMacroCall};
use rover_syntax::red::SyntaxElement;

use crate::annotator::AnnotatorBase;
use crate::annotator::format::ErrorAnnotation;
use crate::framework::annotator::AnnotationHolder;

/// Checks the format strings and the arguments of the standard library format macros
/// (`format!`, `println!`, `write!`, ...) and highlights the format parameters.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsFormatMacroAnnotator;

impl AnnotatorBase for RsFormatMacroAnnotator {
    const NAME: &'static str = "RsFormatMacroAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        todo!()
    }
}

impl RsFormatMacroAnnotator {
    fn add_annotation(
        &self,
        db: &RoverDb,
        holder: &mut AnnotationHolder,
        error: &ErrorAnnotation,
        call: &PsiNode<RsMacroCall>,
    ) {
        todo!()
    }

    fn annotate_missing_format_string(
        &self,
        db: &RoverDb,
        call: &PsiNode<RsMacroCall>,
        macro_: &PsiNode<RsMacro>,
        macro_arguments: &[PsiNode<RsFormatMacroArg>],
        format_string_position: usize,
        holder: &mut AnnotationHolder,
    ) {
        todo!()
    }
}
