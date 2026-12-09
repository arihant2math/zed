//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/ExitPoint.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsBlock, RsBlockExpr, RsCallExpr, RsDotExpr, RsExpr, RsExprStmt, RsFunction, RsLambdaExpr,
    RsMacroExpr, RsRetExpr, RsTryExpr,
};

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::ext::AnyRsFunctionOrLambda;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExitPoint {
    Return {
        e: PsiNode<RsRetExpr>,
    },
    /// `?` or `try!`
    TryExpr {
        e: PsiNode<RsExpr>,
    },
    DivergingExpr {
        e: PsiNode<RsExpr>,
    },
    TailExpr {
        e: PsiNode<RsExpr>,
    },
    /// ```text
    /// fn foo() -> i32 {
    ///     0; // invalid tail statement
    /// }
    /// ```
    ///
    /// This is not a real exit point. Used in `RsExtraSemicolonInspection`.
    InvalidTailStatement {
        stmt: PsiNode<RsExprStmt>,
    },
}

impl ExitPoint {
    pub fn process_rs_function_or_lambda(
        db: &RoverDb,
        fn_: &AnyRsFunctionOrLambda,
        sink: &mut impl FnMut(ExitPoint),
    ) {
        todo!()
    }

    pub fn process_rs_block(
        db: &RoverDb,
        block: &PsiNode<RsBlock>,
        sink: &mut impl FnMut(ExitPoint),
    ) {
        todo!()
    }

    fn process_block_tail_exprs(
        db: &RoverDb,
        block: &PsiNode<RsBlock>,
        sink: &mut impl FnMut(ExitPoint),
    ) {
        todo!()
    }

    fn process_tail_expr(db: &RoverDb, expr: &PsiNode<RsExpr>, sink: &mut impl FnMut(ExitPoint)) {
        todo!()
    }
}

struct ExitPointVisitor<'a, F: FnMut(ExitPoint)> {
    db: &'a RoverDb,
    sink: &'a mut F,
    in_try: u32,
}

impl<'a, F: FnMut(ExitPoint)> ExitPointVisitor<'a, F> {
    fn new(db: &'a RoverDb, sink: &'a mut F) -> Self {
        ExitPointVisitor {
            db,
            sink,
            in_try: 0,
        }
    }

    fn visit_element(&mut self, element: &AnyRsElement) {
        todo!()
    }

    fn accept_children(&mut self, element: &AnyRsElement) {
        todo!()
    }

    fn visit_lambda_expr(&mut self, lambda_expr: &PsiNode<RsLambdaExpr>) {}

    fn visit_function(&mut self, function: &PsiNode<RsFunction>) {}

    fn visit_block_expr(&mut self, block_expr: &PsiNode<RsBlockExpr>) {
        todo!()
    }

    fn visit_ret_expr(&mut self, ret_expr: &PsiNode<RsRetExpr>) {
        (self.sink)(ExitPoint::Return {
            e: ret_expr.clone(),
        });
    }

    fn visit_try_expr(&mut self, try_expr: &PsiNode<RsTryExpr>) {
        todo!()
    }

    fn visit_macro_expr(&mut self, macro_expr: &PsiNode<RsMacroExpr>) {
        todo!()
    }

    fn visit_call_expr(&mut self, call_expr: &PsiNode<RsCallExpr>) {
        todo!()
    }

    fn visit_dot_expr(&mut self, dot_expr: &PsiNode<RsDotExpr>) {
        todo!()
    }
}

fn mark_never_type_as_exit(db: &RoverDb, expr: &PsiNode<RsExpr>, sink: &mut impl FnMut(ExitPoint)) {
    todo!()
}
