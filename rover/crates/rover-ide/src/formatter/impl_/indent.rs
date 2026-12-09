//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/impl/indent.kt

use rover_core::psi::ext::AnyRsLooplikeExpr;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind::*;
use rover_syntax::generated::nodes::{RsExpr, RsIfExpr, RsMatchExpr, RsStructLiteral};
use rover_syntax::red::SyntaxElement;

use crate::formatter::RsFmtContext;
use crate::formatter::blocks::RsFmtBlock;
use crate::formatter::impl_::UtilsAstNodeExt;
use crate::framework::formatting::Indent;

/// The indents of the children of formatting blocks.
pub trait IndentExt {
    fn compute_indent(&self, child: &SyntaxElement, child_ctx: &RsFmtContext) -> Option<Indent>;
}

impl IndentExt for RsFmtBlock {
    fn compute_indent(&self, child: &SyntaxElement, child_ctx: &RsFmtContext) -> Option<Indent> {
        let node = self.node();
        let parent_kind = node.kind();
        let child_kind = child.kind();
        let child_is_expr = RsExpr::can_cast(child_kind);
        if child_kind == RET_TYPE.raw()
            || (child_kind == WHERE_CLAUSE.raw() && self.ctx.rust_settings.indent_where_clause)
        {
            Some(Indent::normal())
        } else if node.is_delimited_block() {
            Some(get_indent_if_not_delim(child, node))
        } else if node.is_flat_block() {
            Some(if child_ctx.met_lbrace {
                get_indent_if_not_delim(child, node)
            } else {
                Indent::none()
            })
        } else if parent_kind == LET_DECL.raw() {
            Some(Indent::continuation_without_first())
        } else if child_is_expr && (parent_kind == MATCH_ARM.raw() || parent_kind == CONSTANT.raw())
        {
            Some(Indent::normal())
        } else if RsIfExpr::can_cast(parent_kind)
            || AnyRsLooplikeExpr::can_cast(parent_kind)
            || RsMatchExpr::can_cast(parent_kind)
            || RsStructLiteral::can_cast(parent_kind)
        {
            Some(Indent::none())
        } else if RsExpr::can_cast(parent_kind) {
            Some(Indent::continuation_without_first())
        } else if child_kind == WHERE_PRED.raw() {
            Some(Indent::continuation_without_first())
        } else if child_kind == DOC_GAP.raw() && child.text().starts_with('*') {
            Some(Indent::spaces(1))
        } else {
            Some(Indent::none())
        }
    }
}

fn get_indent_if_not_delim(child: &SyntaxElement, parent: &SyntaxElement) -> Indent {
    if child.is_block_delim(Some(parent)) {
        Indent::none()
    } else {
        Indent::normal()
    }
}
