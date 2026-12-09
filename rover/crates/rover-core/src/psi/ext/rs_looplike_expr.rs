//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsLooplikeExpr.kt

use rover_syntax::generated::nodes::{RsForExpr, RsLoopExpr, RsWhileExpr};

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsDocAndAttributeOwner, RsLabeledExpression, RsOuterAttributeOwner};

/// An expression that can contain label reference owners: `continue` is only valid inside a
/// loop-like expression, `break` without a label is expected to be inside one.
pub trait RsLooplikeExpr: RsLabeledExpression + RsOuterAttributeOwner {}

any_rs_enum! {
    $ dispatch_looplike_expr;
    /// An IntelliJ-Rust `RsLooplikeExpr`.
    AnyRsLooplikeExpr {
        WhileExpr(RsWhileExpr) = WHILE_EXPR,
        LoopExpr(RsLoopExpr) = LOOP_EXPR,
        ForExpr(RsForExpr) = FOR_EXPR,
    }
}

impl RsLooplikeExpr for PsiNode<RsWhileExpr> {}

impl RsLooplikeExpr for PsiNode<RsLoopExpr> {}

impl RsLooplikeExpr for PsiNode<RsForExpr> {}

impl RsLabeledExpression for AnyRsLooplikeExpr {
    fn label_decl(
        &self,
        db: &rover_db::RoverDb,
    ) -> Option<PsiNode<rover_syntax::generated::nodes::RsLabelDecl>> {
        dispatch_looplike_expr!(self, |it| it.label_decl(db))
    }

    fn block(
        &self,
        db: &rover_db::RoverDb,
    ) -> Option<PsiNode<rover_syntax::generated::nodes::RsBlock>> {
        dispatch_looplike_expr!(self, |it| RsLabeledExpression::block(it, db))
    }
}

impl RsDocAndAttributeOwner for AnyRsLooplikeExpr {}

impl RsOuterAttributeOwner for AnyRsLooplikeExpr {}

impl RsLooplikeExpr for AnyRsLooplikeExpr {}
