//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/doc/psi/ext/IElementType.kt

use crate::generated::SyntaxKind::{self, DOC_DATA, DOC_GAP};

pub fn is_doc_comment_leaf_token(kind: SyntaxKind) -> bool {
    kind == DOC_GAP || kind == DOC_DATA
}
