//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsLabeledExpression.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsBlock, RsBlockExpr, RsBreakExpr, RsForExpr, RsLabelDecl, RsLoopExpr, RsWhileExpr,
};

use crate::psi::element::{PsiNode, RsElement, RsNode};

/// An expression that can have a label: a block or a loop.
pub trait RsLabeledExpression: RsElement {
    fn label_decl(&self, db: &RoverDb) -> Option<PsiNode<RsLabelDecl>>;

    fn block(&self, db: &RoverDb) -> Option<PsiNode<RsBlock>>;
}

any_rs_enum! {
    $ dispatch_labeled_expression;
    /// An IntelliJ-Rust `RsLabeledExpression`.
    AnyRsLabeledExpression {
        BlockExpr(RsBlockExpr) = BLOCK_EXPR,
        WhileExpr(RsWhileExpr) = WHILE_EXPR,
        LoopExpr(RsLoopExpr) = LOOP_EXPR,
        ForExpr(RsForExpr) = FOR_EXPR,
    }
}

macro_rules! labeled_expressions {
    ($($node:ty),+ $(,)?) => {
        $(
            impl RsLabeledExpression for PsiNode<$node> {
                fn label_decl(&self, db: &RoverDb) -> Option<PsiNode<RsLabelDecl>> {
                    self.stub_child(db, |node| node.label_decl())
                }

                fn block(&self, db: &RoverDb) -> Option<PsiNode<RsBlock>> {
                    PsiNode::<$node>::block(self, db)
                }
            }
        )+
    };
}

labeled_expressions!(RsBlockExpr, RsWhileExpr, RsLoopExpr, RsForExpr);

impl RsLabeledExpression for AnyRsLabeledExpression {
    fn label_decl(&self, db: &RoverDb) -> Option<PsiNode<RsLabelDecl>> {
        dispatch_labeled_expression!(self, |it| it.label_decl(db))
    }

    fn block(&self, db: &RoverDb) -> Option<PsiNode<RsBlock>> {
        dispatch_labeled_expression!(self, |it| RsLabeledExpression::block(it, db))
    }
}

pub trait RsLabeledExpressionExt: RsLabeledExpression {
    /// Calls `sink` for the `break` expressions that exit this expression: those with the
    /// label `label`, and unlabeled ones unless `match_only_by_label`.
    fn process_break_exprs(
        &self,
        db: &RoverDb,
        label: Option<&str>,
        match_only_by_label: bool,
        sink: &mut dyn FnMut(PsiNode<RsBreakExpr>),
    ) {
        process_break_exprs(db, &self.psi(), label, match_only_by_label, sink)
    }
}

impl<T: RsLabeledExpression + ?Sized> RsLabeledExpressionExt for T {}

fn process_break_exprs(
    db: &RoverDb,
    element: &PsiNode<RsNode>,
    label: Option<&str>,
    match_only_by_label: bool,
    sink: &mut dyn FnMut(PsiNode<RsBreakExpr>),
) {
    todo!()
}
