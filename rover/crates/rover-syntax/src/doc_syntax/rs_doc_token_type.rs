//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/doc/psi/RsDocTokenType.kt
//!
//! RustDoc token types are [`SyntaxKind`]s; these sets tell them apart from Rust kinds.

use crate::generated::SyntaxKind::{self, *};
use crate::token_set::TokenSet;
use crate::token_type::token_set_of;

/// The composite doc element types (IntelliJ's `RsDocCompositeTokenType`s), which are the
/// kinds of the Markdown nodes inside doc comments.
pub(crate) const RS_DOC_COMPOSITE_TOKEN_TYPES: TokenSet = token_set_of(&[
    DOC_ATX_HEADING,
    DOC_SETEXT_HEADING,
    DOC_EMPHASIS,
    DOC_STRONG,
    DOC_CODE_SPAN,
    DOC_AUTO_LINK,
    DOC_INLINE_LINK,
    DOC_SHORT_REFERENCE_LINK,
    DOC_FULL_REFERENCE_LINK,
    DOC_LINK_DEFINITION,
    DOC_LINK_TEXT,
    DOC_LINK_LABEL,
    DOC_LINK_TITLE,
    DOC_LINK_DESTINATION,
    DOC_CODE_FENCE,
    DOC_CODE_BLOCK,
    DOC_HTML_BLOCK,
    DOC_CODE_FENCE_START_END,
    DOC_CODE_FENCE_LANG,
]);

/// All doc element types (IntelliJ's `RsDocTokenType`s).
pub(crate) const RS_DOC_TOKEN_TYPES: TokenSet =
    token_set_of(&[DOC_DATA, DOC_GAP]).union(RS_DOC_COMPOSITE_TOKEN_TYPES);

pub fn is_doc_token_type(kind: SyntaxKind) -> bool {
    RS_DOC_TOKEN_TYPES.contains(kind.raw())
}

pub fn is_doc_composite_token_type(kind: SyntaxKind) -> bool {
    RS_DOC_COMPOSITE_TOKEN_TYPES.contains(kind.raw())
}
