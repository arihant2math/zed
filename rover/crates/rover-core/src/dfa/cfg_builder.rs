//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/CFGBuilder.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsArrayExpr, RsBinaryExpr, RsBlock, RsBlockExpr, RsBreakExpr, RsCallExpr, RsCastExpr,
    RsContExpr, RsDotExpr, RsExpr, RsExprStmt, RsForExpr, RsIfExpr, RsIndexExpr, RsLabel,
    RsLabelDecl, RsLambdaExpr, RsLetDecl, RsLetExpr, RsLitExpr, RsLoopExpr, RsMacroBodyIdent,
    RsMacroCall, RsMacroExpr, RsMatchArmGuard, RsMatchExpr, RsNamedFieldDecl, RsParenExpr, RsPat,
    RsPatBinding, RsPatConst, RsPatField, RsPatIdent, RsPatRange, RsPatSlice, RsPatStruct,
    RsPatTup, RsPatTupleStruct, RsPatWild, RsPathExpr, RsRangeExpr, RsRetExpr, RsStructLiteral,
    RsStructLiteralField, RsTryExpr, RsTupleExpr, RsUnaryExpr, RsUnitExpr, RsWhileExpr,
};

use crate::dfa::control_flow_graph::{CFGEdgeData, CFGGraph, CFGNode, CFGNodeData};
use crate::psi::element::{AnyRsElement, PsiElement, PsiNode};
use crate::psi::ext::AnyRsLooplikeExpr;
use crate::types::regions::{Scope, ScopeTree};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BlockScope {
    pub block_expr: PsiNode<RsBlockExpr>,
    pub break_node: CFGNode,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LoopScope {
    pub loop_: AnyRsLooplikeExpr,
    pub continue_node: CFGNode,
    pub break_node: CFGNode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScopeCFKind {
    Break,
    Continue,
}

impl ScopeCFKind {
    pub fn select(self, break_node: CFGNode, continue_node: CFGNode) -> CFGNode {
        match self {
            ScopeCFKind::Break => break_node,
            ScopeCFKind::Continue => continue_node,
        }
    }
}

pub struct CFGBuilder<'a> {
    pub db: &'a RoverDb,
    region_scope_tree: &'a ScopeTree,
    pub graph: &'a mut CFGGraph,
    pub entry: CFGNode,
    pub exit: CFGNode,
    termination: CFGNode,
    result: Option<CFGNode>,
    preds: Vec<CFGNode>,
    loop_scopes: Vec<LoopScope>,
    breakable_block_scopes: Vec<BlockScope>,
}

impl<'a> CFGBuilder<'a> {
    pub fn new(
        db: &'a RoverDb,
        region_scope_tree: &'a ScopeTree,
        graph: &'a mut CFGGraph,
        entry: CFGNode,
        exit: CFGNode,
        termination: CFGNode,
    ) -> CFGBuilder<'a> {
        CFGBuilder {
            db,
            region_scope_tree,
            graph,
            entry,
            exit,
            termination,
            result: None,
            preds: Vec::new(),
            loop_scopes: Vec::new(),
            breakable_block_scopes: Vec::new(),
        }
    }

    fn pred(&self) -> CFGNode {
        *self
            .preds
            .last()
            .expect("invariant: `pred` is only queried while an element is processed")
    }

    fn finish_with(&mut self, value: CFGNode) {
        self.result = Some(value);
    }

    fn finish_with_ast_node(&mut self, element: &impl PsiElement, preds: &[CFGNode]) {
        let node = self.add_ast_node(element, preds);
        self.finish_with(node);
    }

    fn finish_with_unreachable_node(&mut self, end: Option<CFGNode>) {
        todo!()
    }

    fn with_loop_scope(&mut self, loop_scope: LoopScope, callable: impl FnOnce(&mut Self)) {
        self.loop_scopes.push(loop_scope);
        callable(self);
        self.loop_scopes.pop();
    }

    fn with_block_scope(&mut self, block_scope: BlockScope, callable: impl FnOnce(&mut Self)) {
        self.breakable_block_scopes.push(block_scope);
        callable(self);
        self.breakable_block_scopes.pop();
    }

    fn add_ast_node(&mut self, element: &impl PsiElement, preds: &[CFGNode]) -> CFGNode {
        todo!()
    }

    fn add_dummy_node(&mut self, preds: &[CFGNode]) -> CFGNode {
        self.add_node(CFGNodeData::Dummy, preds)
    }

    fn add_unreachable_node(&mut self) -> CFGNode {
        self.add_node(CFGNodeData::Unreachable, &[])
    }

    fn add_node(&mut self, data: CFGNodeData, preds: &[CFGNode]) -> CFGNode {
        let new_node = self.graph.add_node(data);
        for &pred in preds {
            self.add_contained_edge(pred, new_node);
        }
        new_node
    }

    pub fn add_contained_edge(&mut self, source: CFGNode, target: CFGNode) {
        self.graph
            .add_edge(source, target, CFGEdgeData::new(Vec::new()));
    }

    fn add_returning_edge(&mut self, from_node: CFGNode) {
        todo!()
    }

    fn add_termination_edge(&mut self, from_node: CFGNode) {
        todo!()
    }

    fn add_exiting_edge(
        &mut self,
        from_expr: &PsiNode<RsExpr>,
        from_node: CFGNode,
        target_scope: &Scope,
        to_node: CFGNode,
    ) {
        todo!()
    }

    fn find_scope_edge(
        &self,
        expr: &PsiNode<RsExpr>,
        label: Option<&PsiNode<RsLabel>>,
        kind: ScopeCFKind,
    ) -> Option<(Scope, CFGNode)> {
        todo!()
    }

    fn straight_line(
        &mut self,
        expr: &impl PsiElement,
        pred: CFGNode,
        sub_exprs: &[Option<PsiNode<RsExpr>>],
    ) -> CFGNode {
        todo!()
    }

    pub fn process(&mut self, element: Option<&impl PsiElement>, pred: CFGNode) -> CFGNode {
        todo!()
    }

    fn accept(&mut self, element: &AnyRsElement) {
        todo!()
    }

    fn process_sub_pats(&mut self, pat: &impl PsiElement, sub_pats: &[PsiNode<RsPat>]) -> CFGNode {
        todo!()
    }

    fn process_condition_pats(&mut self, let_expr: &PsiNode<RsLetExpr>, pred: CFGNode) -> CFGNode {
        todo!()
    }

    fn process_call(
        &mut self,
        call_expr: &impl PsiElement,
        func_or_receiver: Option<&PsiNode<RsExpr>>,
        args: &[Option<PsiNode<RsExpr>>],
    ) -> CFGNode {
        todo!()
    }

    fn visit_block(&mut self, block: &PsiNode<RsBlock>) {
        todo!()
    }

    fn visit_let_decl(&mut self, let_decl: &PsiNode<RsLetDecl>) {
        todo!()
    }

    fn visit_let_expr(&mut self, let_expr: &PsiNode<RsLetExpr>) {
        todo!()
    }

    fn visit_named_field_decl(&mut self, field_decl: &PsiNode<RsNamedFieldDecl>) {
        let pred = self.pred();
        self.finish_with(pred);
    }

    fn visit_label_decl(&mut self, label_decl: &PsiNode<RsLabelDecl>) {
        let pred = self.pred();
        self.finish_with(pred);
    }

    fn visit_expr_stmt(&mut self, expr_stmt: &PsiNode<RsExprStmt>) {
        todo!()
    }

    fn visit_pat_ident(&mut self, pat_ident: &PsiNode<RsPatIdent>) {
        todo!()
    }

    fn visit_pat_binding(&mut self, pat_binding: &PsiNode<RsPatBinding>) {
        let pred = self.pred();
        self.finish_with_ast_node(pat_binding, &[pred]);
    }

    fn visit_pat_range(&mut self, pat_range: &PsiNode<RsPatRange>) {
        let pred = self.pred();
        self.finish_with_ast_node(pat_range, &[pred]);
    }

    fn visit_pat_const(&mut self, pat_const: &PsiNode<RsPatConst>) {
        let pred = self.pred();
        self.finish_with_ast_node(pat_const, &[pred]);
    }

    fn visit_pat_wild(&mut self, pat_wild: &PsiNode<RsPatWild>) {
        let pred = self.pred();
        self.finish_with_ast_node(pat_wild, &[pred]);
    }

    fn visit_path_expr(&mut self, path_expr: &PsiNode<RsPathExpr>) {
        let pred = self.pred();
        self.finish_with_ast_node(path_expr, &[pred]);
    }

    fn visit_macro_body_ident(&mut self, macro_body_ident: &PsiNode<RsMacroBodyIdent>) {
        let pred = self.pred();
        self.finish_with_ast_node(macro_body_ident, &[pred]);
    }

    fn visit_macro_expr(&mut self, macro_expr: &PsiNode<RsMacroExpr>) {
        todo!()
    }

    fn visit_macro_call(&mut self, macro_call: &PsiNode<RsMacroCall>) {
        todo!()
    }

    fn visit_range_expr(&mut self, range_expr: &PsiNode<RsRangeExpr>) {
        todo!()
    }

    fn visit_pat_tup(&mut self, pat_tup: &PsiNode<RsPatTup>) {
        todo!()
    }

    fn visit_pat_tuple_struct(&mut self, pat_tuple_struct: &PsiNode<RsPatTupleStruct>) {
        todo!()
    }

    fn visit_pat_struct(&mut self, pat_struct: &PsiNode<RsPatStruct>) {
        todo!()
    }

    fn visit_pat_field(&mut self, pat_field: &PsiNode<RsPatField>) {
        todo!()
    }

    fn visit_pat_slice(&mut self, pat_slice: &PsiNode<RsPatSlice>) {
        todo!()
    }

    fn visit_block_expr(&mut self, block_expr: &PsiNode<RsBlockExpr>) {
        todo!()
    }

    fn visit_if_expr(&mut self, if_expr: &PsiNode<RsIfExpr>) {
        todo!()
    }

    fn visit_while_expr(&mut self, while_expr: &PsiNode<RsWhileExpr>) {
        todo!()
    }

    fn visit_loop_expr(&mut self, loop_expr: &PsiNode<RsLoopExpr>) {
        todo!()
    }

    fn visit_for_expr(&mut self, for_expr: &PsiNode<RsForExpr>) {
        todo!()
    }

    fn visit_binary_expr(&mut self, binary_expr: &PsiNode<RsBinaryExpr>) {
        todo!()
    }

    fn visit_ret_expr(&mut self, ret_expr: &PsiNode<RsRetExpr>) {
        todo!()
    }

    fn visit_break_expr(&mut self, break_expr: &PsiNode<RsBreakExpr>) {
        todo!()
    }

    fn visit_cont_expr(&mut self, cont_expr: &PsiNode<RsContExpr>) {
        todo!()
    }

    fn visit_array_expr(&mut self, array_expr: &PsiNode<RsArrayExpr>) {
        todo!()
    }

    fn visit_call_expr(&mut self, call_expr: &PsiNode<RsCallExpr>) {
        todo!()
    }

    fn visit_index_expr(&mut self, index_expr: &PsiNode<RsIndexExpr>) {
        todo!()
    }

    fn visit_unary_expr(&mut self, unary_expr: &PsiNode<RsUnaryExpr>) {
        todo!()
    }

    fn visit_tuple_expr(&mut self, tuple_expr: &PsiNode<RsTupleExpr>) {
        todo!()
    }

    fn visit_struct_literal(&mut self, struct_literal: &PsiNode<RsStructLiteral>) {
        todo!()
    }

    fn visit_struct_literal_field(&mut self, field: &PsiNode<RsStructLiteralField>) {
        todo!()
    }

    fn visit_cast_expr(&mut self, cast_expr: &PsiNode<RsCastExpr>) {
        todo!()
    }

    fn visit_dot_expr(&mut self, dot_expr: &PsiNode<RsDotExpr>) {
        todo!()
    }

    fn visit_lit_expr(&mut self, lit_expr: &PsiNode<RsLitExpr>) {
        let pred = self.pred();
        self.finish_with_ast_node(lit_expr, &[pred]);
    }

    fn visit_unit_expr(&mut self, unit_expr: &PsiNode<RsUnitExpr>) {
        let pred = self.pred();
        self.finish_with_ast_node(unit_expr, &[pred]);
    }

    fn visit_match_expr(&mut self, match_expr: &PsiNode<RsMatchExpr>) {
        todo!()
    }

    fn visit_match_arm_guard(&mut self, guard: &PsiNode<RsMatchArmGuard>) {
        todo!()
    }

    fn visit_paren_expr(&mut self, paren_expr: &PsiNode<RsParenExpr>) {
        todo!()
    }

    fn visit_try_expr(&mut self, try_expr: &PsiNode<RsTryExpr>) {
        todo!()
    }

    //
    //     [pred] -----
    //       |        |
    //       v 1      |
    //    [expr]      |
    //       |        |
    //       v 3      |
    // [lambdaExpr] <-+
    //
    fn visit_lambda_expr(&mut self, lambda_expr: &PsiNode<RsLambdaExpr>) {
        todo!()
    }

    fn visit_element(&mut self, element: &AnyRsElement) {
        let pred = self.pred();
        self.finish_with(pred);
    }
}
