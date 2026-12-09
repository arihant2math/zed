//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsLiteralAnnotator.kt

use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::SyntaxElement;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::framework::annotator::AnnotationHolder;

/// Reports invalid literal suffixes, empty or too long character literals and unclosed quotes.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsLiteralAnnotator;

impl AnnotatorBase for RsLiteralAnnotator {
    const NAME: &'static str = "RsLiteralAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        todo!()
    }
}

/// The name of a literal token kind in messages, e.g. `integer literal`.
fn display_name(kind: SyntaxKind) -> &'static str {
    match kind {
        SyntaxKind::INTEGER_LITERAL => "integer literal",
        SyntaxKind::FLOAT_LITERAL => "float literal",

        SyntaxKind::CHAR_LITERAL => "char literal",
        SyntaxKind::BYTE_LITERAL => "byte literal",

        SyntaxKind::STRING_LITERAL => "string literal",
        SyntaxKind::BYTE_STRING_LITERAL => "byte string literal",
        SyntaxKind::CSTRING_LITERAL => "C string literal",

        SyntaxKind::RAW_STRING_LITERAL => "raw string literal",
        SyntaxKind::RAW_BYTE_STRING_LITERAL => "raw byte string literal",
        SyntaxKind::RAW_CSTRING_LITERAL => "raw C string literal",

        _ => kind.debug_name(),
    }
}
