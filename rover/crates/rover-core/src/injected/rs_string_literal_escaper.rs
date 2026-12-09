//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/injected/RsStringLiteralEscaper.kt

use rover_db::RoverDb;
use rover_syntax::ast_traits::support;
use rover_syntax::escapes::{
    LiteralTextEscaper, SimpleMultiLineTextEscaper, rust_literal_text_escaper,
};
use rover_syntax::generated::nodes::RsLitExpr;
use rover_syntax::token_type::{RS_ALL_STRING_LITERALS, RS_RAW_LITERALS};

use crate::psi::element::PsiNode;

/// The escaper of the string literal `lit`. Panics if `lit` is not a string literal.
pub fn escaper_for_literal(db: &RoverDb, lit: &PsiNode<RsLitExpr>) -> Box<dyn LiteralTextEscaper> {
    let node = lit.syntax(db);
    let token = support::token_in(&node, RS_ALL_STRING_LITERALS)
        .unwrap_or_else(|| panic!("`{}` is not a string literal", node.text()));
    if RS_RAW_LITERALS.contains(token.kind()) {
        Box::new(SimpleMultiLineTextEscaper)
    } else {
        Box::new(rust_literal_text_escaper())
    }
}
