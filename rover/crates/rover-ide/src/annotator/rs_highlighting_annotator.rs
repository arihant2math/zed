//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsHighlightingAnnotator.kt

use rover_base::user_data::Key;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind::*;
use rover_syntax::red::SyntaxElement;
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{RS_CONTEXTUAL_KEYWORDS, RS_LITERALS, token_set_of};

use crate::annotator::annotator_base::AnnotatorBase;
use crate::framework::annotator::AnnotationHolder;

static IS_TODO_HIGHLIGHTING_ENABLED: Key<bool> = Key::new("IS_TODO_HIGHLIGHTING_ENABLED");

const HIGHLIGHTED_ELEMENTS: TokenSet = token_set_of(&[
    DOLLAR,
    IDENTIFIER,
    QUOTE_IDENTIFIER,
    SELF,
    FLOAT_LITERAL,
    Q,
    COLON,
    MUL,
    PLUS,
    LPAREN,
    LBRACE,
    RPAREN,
    RBRACE,
    EXCL,
])
.union(RS_CONTEXTUAL_KEYWORDS)
.union(RS_LITERALS);

/// Semantic highlighting of leaves: references colored by what they resolve to, declarations,
/// macros, contextual keywords and literals in attributes. Leaves in macro call bodies are
/// colored by their expansions.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsHighlightingAnnotator;

impl AnnotatorBase for RsHighlightingAnnotator {
    const NAME: &'static str = "RsHighlightingAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        todo!()
    }
}
