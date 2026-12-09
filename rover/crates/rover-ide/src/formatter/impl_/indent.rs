//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/impl/indent.kt

use rover_syntax::red::SyntaxElement;

use crate::formatter::blocks::RsFmtBlock;
use crate::formatter::impl_::UtilsAstNodeExt;
use crate::formatter::RsFmtContext;
use crate::framework::formatting::Indent;

/// The indents of the children of formatting blocks.
pub trait IndentExt {
    fn compute_indent(&self, child: &SyntaxElement, child_ctx: &RsFmtContext) -> Option<Indent>;
}

impl IndentExt for RsFmtBlock {
    fn compute_indent(&self, child: &SyntaxElement, child_ctx: &RsFmtContext) -> Option<Indent> {
        todo!()
    }
}

fn get_indent_if_not_delim(child: &SyntaxElement, parent: &SyntaxElement) -> Indent {
    if child.is_block_delim(Some(parent)) {
        Indent::none()
    } else {
        Indent::normal()
    }
}
