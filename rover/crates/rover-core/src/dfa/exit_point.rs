//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/ExitPoint.kt

use rover_base::cancel::check_canceled_current;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsBlock, RsBlockExpr, RsCallExpr, RsDotExpr, RsExpr, RsExprStmt, RsFunction, RsIfExpr,
    RsLambdaExpr, RsLoopExpr, RsMacroExpr, RsMatchExpr, RsRetExpr, RsTryExpr,
};
use rover_syntax::red::SyntaxNode;

use crate::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use crate::psi::ext::{
    AnyRsFunctionOrLambda, RsBlockExprExt, RsBlockExt, RsFunctionExt, RsLabeledExpression,
    RsLabeledExpressionExt, RsMacroCallExt, RsNamedElement, RsStmtRsExprStmtExt,
};
use crate::types::ExtensionsRsExprExt;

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
        match fn_ {
            AnyRsFunctionOrLambda::Function(function) => {
                let Some(block) = function.block(db) else {
                    return;
                };
                ExitPoint::process_rs_block(db, &block, sink);
            }
            AnyRsFunctionOrLambda::LambdaExpr(lambda) => {
                let Some(expr) = lambda.expr(db) else {
                    return;
                };
                match expr.cast::<RsBlockExpr>() {
                    Some(block_expr) => {
                        let Some(block) = block_expr.block(db) else {
                            return;
                        };
                        ExitPoint::process_rs_block(db, &block, sink);
                    }
                    None => ExitPoint::process_tail_expr(db, &expr, sink),
                }
            }
        }
    }

    pub fn process_rs_block(
        db: &RoverDb,
        block: &PsiNode<RsBlock>,
        sink: &mut impl FnMut(ExitPoint),
    ) {
        let mut visitor = ExitPointVisitor::new(db, &mut *sink);
        visitor.accept_children(&block.syntax(db));
        ExitPoint::process_block_tail_exprs(db, block, sink);
    }

    fn process_block_tail_exprs(
        db: &RoverDb,
        block: &PsiNode<RsBlock>,
        sink: &mut impl FnMut(ExitPoint),
    ) {
        let stmts_and_tail_expr = block.expanded_stmts_and_tail_expr(db);
        let (stmts, tail_expr) = &*stmts_and_tail_expr;
        if let Some(tail_expr) = tail_expr {
            ExitPoint::process_tail_expr(db, tail_expr, sink);
        } else if let Some(last_stmt) = stmts.last().and_then(|it| it.cast::<RsExprStmt>())
            && last_stmt.has_semicolon(db)
            && !last_stmt
                .expr(db)
                .is_some_and(|expr| expr.type_(db).is_never())
        {
            sink(ExitPoint::InvalidTailStatement { stmt: last_stmt });
        }
    }

    fn process_tail_expr(db: &RoverDb, expr: &PsiNode<RsExpr>, sink: &mut impl FnMut(ExitPoint)) {
        if let Some(block_expr) = expr.cast::<RsBlockExpr>() {
            if block_expr.is_try(db) || block_expr.is_async(db) {
                sink(ExitPoint::TailExpr { e: expr.clone() });
                return;
            }
            let label = block_expr.label_decl(db).and_then(|it| it.name(db));
            if let Some(label) = label {
                block_expr.process_break_exprs(db, Some(&label), true, &mut |break_expr| {
                    if let Some(e) = break_expr.cast::<RsExpr>() {
                        sink(ExitPoint::TailExpr { e });
                    }
                });
            }
            if let Some(block) = block_expr.block(db) {
                ExitPoint::process_block_tail_exprs(db, &block, sink);
            }
        } else if let Some(if_expr) = expr.cast::<RsIfExpr>() {
            if let Some(if_block) = if_expr.block(db) {
                ExitPoint::process_block_tail_exprs(db, &if_block, sink);
            }
            let Some(else_branch) = if_expr.try_syntax_node(db).and_then(|it| it.else_branch())
            else {
                return;
            };
            if let Some(else_block) = else_branch.block() {
                ExitPoint::process_block_tail_exprs(db, &PsiNode::new(else_block), sink);
            }
            if let Some(else_if) = else_branch.if_expr() {
                let else_if = PsiNode::new(else_if);
                if let Some(else_if) = else_if.cast::<RsExpr>() {
                    ExitPoint::process_tail_expr(db, &else_if, sink);
                }
            }
        } else if let Some(match_expr) = expr.cast::<RsMatchExpr>() {
            let arms = match_expr
                .try_syntax_node(db)
                .and_then(|it| it.match_body())
                .map(|it| it.match_arm_list().collect::<Vec<_>>())
                .unwrap_or_default();
            for arm in arms {
                let Some(arm_expr) = arm.expr() else {
                    continue;
                };
                ExitPoint::process_tail_expr(db, &PsiNode::new(arm_expr), sink);
            }
        } else if let Some(loop_expr) = expr.cast::<RsLoopExpr>() {
            let label = loop_expr.label_decl(db).and_then(|it| it.name(db));
            loop_expr.process_break_exprs(db, label.as_deref(), false, &mut |break_expr| {
                if let Some(e) = break_expr.cast::<RsExpr>() {
                    sink(ExitPoint::TailExpr { e });
                }
            });
        } else {
            sink(ExitPoint::TailExpr { e: expr.clone() });
        }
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
        match element {
            AnyRsElement::LambdaExpr(it) => self.visit_lambda_expr(it),
            AnyRsElement::Function(it) => self.visit_function(it),
            AnyRsElement::BlockExpr(it) => self.visit_block_expr(it),
            AnyRsElement::RetExpr(it) => self.visit_ret_expr(it),
            AnyRsElement::TryExpr(it) => self.visit_try_expr(it),
            AnyRsElement::MacroExpr(it) => self.visit_macro_expr(it),
            AnyRsElement::CallExpr(it) => self.visit_call_expr(it),
            AnyRsElement::DotExpr(it) => self.visit_dot_expr(it),
            _ => self.accept_children(&element.syntax(self.db)),
        }
    }

    fn visit_node(&mut self, node: SyntaxNode) {
        match AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(node.clone()))) {
            Some(element) => self.visit_element(&element),
            None => self.accept_children(&node),
        }
    }

    fn accept_children(&mut self, node: &SyntaxNode) {
        check_canceled_current();
        for child in node.children() {
            self.visit_node(child);
        }
    }

    fn visit_lambda_expr(&mut self, _lambda_expr: &PsiNode<RsLambdaExpr>) {}

    fn visit_function(&mut self, _function: &PsiNode<RsFunction>) {}

    fn visit_block_expr(&mut self, block_expr: &PsiNode<RsBlockExpr>) {
        let node = block_expr.syntax(self.db);
        if block_expr.is_try(self.db) {
            self.in_try += 1;
            self.accept_children(&node);
            self.in_try -= 1;
        } else if !block_expr.is_async(self.db) {
            self.accept_children(&node);
        }
    }

    fn visit_ret_expr(&mut self, ret_expr: &PsiNode<RsRetExpr>) {
        (self.sink)(ExitPoint::Return {
            e: ret_expr.clone(),
        });
    }

    fn visit_try_expr(&mut self, try_expr: &PsiNode<RsTryExpr>) {
        if let Some(expr) = try_expr.expr(self.db) {
            self.accept_children(&expr.syntax(self.db));
        }
        if self.in_try == 0
            && let Some(e) = try_expr.cast::<RsExpr>()
        {
            (self.sink)(ExitPoint::TryExpr { e });
        }
    }

    fn visit_macro_expr(&mut self, macro_expr: &PsiNode<RsMacroExpr>) {
        self.accept_children(&macro_expr.syntax(self.db));

        let Some(e) = macro_expr.cast::<RsExpr>() else {
            return;
        };
        let is_std_try = macro_expr
            .macro_call(self.db)
            .is_some_and(|it| it.is_std_try_macro(self.db));
        if is_std_try && self.in_try == 0 {
            (self.sink)(ExitPoint::TryExpr { e: e.clone() });
        }

        mark_never_type_as_exit(self.db, &e, self.sink);
    }

    fn visit_call_expr(&mut self, call_expr: &PsiNode<RsCallExpr>) {
        self.accept_children(&call_expr.syntax(self.db));
        if let Some(e) = call_expr.cast::<RsExpr>() {
            mark_never_type_as_exit(self.db, &e, self.sink);
        }
    }

    fn visit_dot_expr(&mut self, dot_expr: &PsiNode<RsDotExpr>) {
        self.accept_children(&dot_expr.syntax(self.db));
        if let Some(e) = dot_expr.cast::<RsExpr>() {
            mark_never_type_as_exit(self.db, &e, self.sink);
        }
    }
}

fn mark_never_type_as_exit(db: &RoverDb, expr: &PsiNode<RsExpr>, sink: &mut impl FnMut(ExitPoint)) {
    if expr.type_(db).is_never() {
        sink(ExitPoint::DivergingExpr { e: expr.clone() });
    }
}
