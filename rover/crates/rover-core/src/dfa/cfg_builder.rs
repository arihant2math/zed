//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/CFGBuilder.kt

use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsArrayExpr, RsBinaryExpr, RsBlock, RsBlockExpr, RsBreakExpr, RsCallExpr, RsCastExpr,
    RsContExpr, RsDotExpr, RsExpr, RsExprStmt, RsForExpr, RsIfExpr, RsIndexExpr, RsLabel,
    RsLabelDecl, RsLambdaExpr, RsLetDecl, RsLetExpr, RsLitExpr, RsLoopExpr, RsMacroBodyIdent,
    RsMacroCall, RsMacroExpr, RsMatchArmGuard, RsMatchExpr, RsNamedFieldDecl, RsOrPat, RsParenExpr,
    RsPat, RsPatBinding, RsPatConst, RsPatField, RsPatIdent, RsPatRange, RsPatSlice, RsPatStruct,
    RsPatTup, RsPatTupleStruct, RsPatWild, RsPathExpr, RsRangeExpr, RsRetExpr, RsStructLiteral,
    RsStructLiteralField, RsTryExpr, RsTupleExpr, RsUnaryExpr, RsUnitExpr, RsValueArgumentList,
    RsWhileExpr,
};

use crate::dfa::control_flow_graph::{CFGEdgeData, CFGGraph, CFGNode, CFGNodeData};
use crate::macros::builtin::format_parser::format_macro_captures;
use crate::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use crate::psi::ext::{
    AnyRsLooplikeExpr, AnyRsOuterAttributeOwner, RsBinaryOpExt, RsBlockExprExt, RsBlockExt,
    RsDocAndAttributeOwnerExt, RsLabelReferenceOwner, RsLabeledExpression, RsLetExprExt,
    RsMacroCallExt, RsMatchArmExt, RsMatchExprExt, RsPossibleMacroCallExt, RsReferenceElement,
};
use crate::types::extensions::ExtensionsRsExprExt;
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
        if let Some(end) = end {
            self.add_termination_edge(end);
        }
        let node = self.add_unreachable_node();
        self.finish_with(node);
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
        self.add_node(CFGNodeData::AST(any_element(element)), preds)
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

    /// The loops being processed, innermost first.
    fn enclosing_loops(&self) -> Vec<AnyRsElement> {
        self.loop_scopes
            .iter()
            .rev()
            .map(|scope| scope.loop_.clone().into())
            .collect()
    }

    fn add_returning_edge(&mut self, from_node: CFGNode) {
        let data = CFGEdgeData::new(self.enclosing_loops());
        self.graph.add_edge(from_node, self.exit, data);
    }

    fn add_termination_edge(&mut self, from_node: CFGNode) {
        let data = CFGEdgeData::new(self.enclosing_loops());
        self.graph.add_edge(from_node, self.termination, data);
    }

    fn add_exiting_edge(
        &mut self,
        from_expr: &PsiNode<RsExpr>,
        from_node: CFGNode,
        target_scope: &Scope,
        to_node: CFGNode,
    ) {
        let mut exiting_scopes = Vec::new();
        let mut scope = Scope::Node(any_element(from_expr));
        while scope != *target_scope {
            exiting_scopes.push(scope.element());
            match self.region_scope_tree.get_enclosing_scope(&scope) {
                Some(enclosing) => scope = enclosing,
                None => break,
            }
        }
        self.graph
            .add_edge(from_node, to_node, CFGEdgeData::new(exiting_scopes));
    }

    fn find_scope_edge(
        &self,
        expr: &PsiNode<RsExpr>,
        label: Option<&PsiNode<RsLabel>>,
        kind: ScopeCFKind,
    ) -> Option<(Scope, CFGNode)> {
        let db = self.db;
        if let Some(label) = label {
            let label_declaration = label.reference(db)?.resolve(db)?.node_key();
            let declares_label = |decl: Option<PsiNode<RsLabelDecl>>| {
                decl.is_some_and(|decl| decl.node_key() == label_declaration)
            };

            // Try to find the corresponding labeled block.
            for scope in self.breakable_block_scopes.iter().rev() {
                if declares_label(scope.block_expr.label_decl(db)) {
                    return Some((
                        Scope::Node(scope.block_expr.clone().into()),
                        scope.break_node,
                    ));
                }
            }
            // If there is none, try to find the corresponding labeled loop.
            for scope in self.loop_scopes.iter().rev() {
                if declares_label(scope.loop_.label_decl(db)) {
                    let node = kind.select(scope.break_node, scope.continue_node);
                    return Some((Scope::Node(scope.loop_.clone().into()), node));
                }
            }
        } else {
            // Otherwise, try to find the corresponding loop.
            let expr_block = expr
                .contexts(db)
                .find_map(AnyRsLooplikeExpr::from_psi_node)
                .and_then(|loop_| loop_.block(db));

            for scope in self.loop_scopes.iter().rev() {
                if scope.loop_.block(db) == expr_block {
                    let node = kind.select(scope.break_node, scope.continue_node);
                    return Some((Scope::Node(scope.loop_.clone().into()), node));
                }
            }
        }

        None
    }

    fn straight_line(
        &mut self,
        expr: &impl PsiElement,
        pred: CFGNode,
        sub_exprs: &[Option<PsiNode<RsExpr>>],
    ) -> CFGNode {
        let sub_exprs_exit = self.process_all(sub_exprs.iter().flatten(), pred);
        self.add_ast_node(expr, &[sub_exprs_exit])
    }

    pub fn process(&mut self, element: Option<&impl PsiElement>, pred: CFGNode) -> CFGNode {
        let Some(element) = element else {
            return pred;
        };
        let psi = element.psi();

        // Conditionally disabled code should be ignored since it does not affect the execution
        // https://doc.rust-lang.org/reference/expressions.html#expression-attributes
        if let Some(owner) = AnyRsOuterAttributeOwner::from_psi_node(psi.clone())
            && !owner.exists_after_expansion_self(self.db)
        {
            return pred;
        }

        self.result = None;
        let old_preds_size = self.preds.len();
        self.preds.push(pred);
        match AnyRsElement::from_psi_node(psi) {
            Some(element) => self.accept(&element),
            None => self.finish_with(pred),
        }
        self.preds.pop();
        debug_assert_eq!(self.preds.len(), old_preds_size);

        self.result.unwrap_or_else(|| {
            tracing::error!("Processing ended inconclusively");
            pred
        })
    }

    /// Processes `elements` one after another, starting from `pred`.
    fn process_all<'e, E: PsiElement + 'e>(
        &mut self,
        elements: impl IntoIterator<Item = &'e E>,
        pred: CFGNode,
    ) -> CFGNode {
        elements
            .into_iter()
            .fold(pred, |acc, element| self.process(Some(element), acc))
    }

    fn accept(&mut self, element: &AnyRsElement) {
        match element {
            AnyRsElement::Block(it) => self.visit_block(it),
            AnyRsElement::LetDecl(it) => self.visit_let_decl(it),
            AnyRsElement::LetExpr(it) => self.visit_let_expr(it),
            AnyRsElement::NamedFieldDecl(it) => self.visit_named_field_decl(it),
            AnyRsElement::LabelDecl(it) => self.visit_label_decl(it),
            AnyRsElement::ExprStmt(it) => self.visit_expr_stmt(it),
            AnyRsElement::PatIdent(it) => self.visit_pat_ident(it),
            AnyRsElement::PatBinding(it) => self.visit_pat_binding(it),
            AnyRsElement::PatRange(it) => self.visit_pat_range(it),
            AnyRsElement::PatConst(it) => self.visit_pat_const(it),
            AnyRsElement::PatWild(it) => self.visit_pat_wild(it),
            AnyRsElement::PathExpr(it) => self.visit_path_expr(it),
            AnyRsElement::MacroBodyIdent(it) => self.visit_macro_body_ident(it),
            AnyRsElement::MacroExpr(it) => self.visit_macro_expr(it),
            AnyRsElement::MacroCall(it) => self.visit_macro_call(it),
            AnyRsElement::RangeExpr(it) => self.visit_range_expr(it),
            AnyRsElement::PatTup(it) => self.visit_pat_tup(it),
            AnyRsElement::PatTupleStruct(it) => self.visit_pat_tuple_struct(it),
            AnyRsElement::PatStruct(it) => self.visit_pat_struct(it),
            AnyRsElement::PatField(it) => self.visit_pat_field(it),
            AnyRsElement::PatSlice(it) => self.visit_pat_slice(it),
            AnyRsElement::OrPat(it) => self.visit_or_pat(it),
            AnyRsElement::BlockExpr(it) => self.visit_block_expr(it),
            AnyRsElement::IfExpr(it) => self.visit_if_expr(it),
            AnyRsElement::WhileExpr(it) => self.visit_while_expr(it),
            AnyRsElement::LoopExpr(it) => self.visit_loop_expr(it),
            AnyRsElement::ForExpr(it) => self.visit_for_expr(it),
            AnyRsElement::BinaryExpr(it) => self.visit_binary_expr(it),
            AnyRsElement::RetExpr(it) => self.visit_ret_expr(it),
            AnyRsElement::BreakExpr(it) => self.visit_break_expr(it),
            AnyRsElement::ContExpr(it) => self.visit_cont_expr(it),
            AnyRsElement::ArrayExpr(it) => self.visit_array_expr(it),
            AnyRsElement::CallExpr(it) => self.visit_call_expr(it),
            AnyRsElement::IndexExpr(it) => self.visit_index_expr(it),
            AnyRsElement::UnaryExpr(it) => self.visit_unary_expr(it),
            AnyRsElement::TupleExpr(it) => self.visit_tuple_expr(it),
            AnyRsElement::StructLiteral(it) => self.visit_struct_literal(it),
            AnyRsElement::StructLiteralField(it) => self.visit_struct_literal_field(it),
            AnyRsElement::CastExpr(it) => self.visit_cast_expr(it),
            AnyRsElement::DotExpr(it) => self.visit_dot_expr(it),
            AnyRsElement::LitExpr(it) => self.visit_lit_expr(it),
            AnyRsElement::UnitExpr(it) => self.visit_unit_expr(it),
            AnyRsElement::MatchExpr(it) => self.visit_match_expr(it),
            AnyRsElement::MatchArmGuard(it) => self.visit_match_arm_guard(it),
            AnyRsElement::ParenExpr(it) => self.visit_paren_expr(it),
            AnyRsElement::TryExpr(it) => self.visit_try_expr(it),
            AnyRsElement::LambdaExpr(it) => self.visit_lambda_expr(it),
            _ => self.visit_element(element),
        }
    }

    fn process_sub_pats(&mut self, pat: &impl PsiElement, sub_pats: &[PsiNode<RsPat>]) -> CFGNode {
        let pred = self.pred();
        let pats_exit = self.process_all(sub_pats, pred);
        self.add_ast_node(pat, &[pats_exit])
    }

    fn process_condition_pats(&mut self, let_expr: &PsiNode<RsLetExpr>, pred: CFGNode) -> CFGNode {
        #[allow(deprecated)]
        let Some(pats) = let_expr.pat_list(self.db) else {
            return pred;
        };
        let condition_exit = self.add_dummy_node(&[]);
        for pat in &pats {
            let pat_exit = self.process(Some(pat), pred);
            self.add_contained_edge(pat_exit, condition_exit);
        }
        condition_exit
    }

    fn process_call(
        &mut self,
        call_expr: &impl PsiElement,
        func_or_receiver: Option<&PsiNode<RsExpr>>,
        args: &[Option<PsiNode<RsExpr>>],
    ) -> CFGNode {
        let pred = self.pred();
        let func_or_receiver_exit = self.process(func_or_receiver, pred);
        let call_exit = self.straight_line(call_expr, func_or_receiver_exit, args);
        if self.is_never(call_expr) {
            self.add_termination_edge(call_exit);
            self.add_unreachable_node()
        } else {
            call_exit
        }
    }

    /// Whether `expr` is an expression of type `!`.
    fn is_never(&self, expr: &impl PsiElement) -> bool {
        expr.psi()
            .cast::<RsExpr>()
            .is_some_and(|expr| expr.type_(self.db).is_never())
    }

    fn process_guard(
        &mut self,
        guard: &PsiNode<RsMatchArmGuard>,
        prev_guards: &mut Vec<CFGNode>,
        guard_start: CFGNode,
    ) -> CFGNode {
        let guard_exit = self.process(Some(guard), guard_start);

        for &prev_guard in prev_guards.iter() {
            self.add_contained_edge(prev_guard, guard_start);
        }
        prev_guards.clear();
        prev_guards.push(guard_exit);

        guard_exit
    }

    fn visit_block(&mut self, block: &PsiNode<RsBlock>) {
        let expanded = block.expanded_stmts_and_tail_expr(self.db);
        let (expanded_stmts, tail_expr) = &*expanded;
        let pred = self.pred();
        let stmts_exit = self.process_all(expanded_stmts, pred);
        let expr_exit = self.process(tail_expr.as_ref(), stmts_exit);
        self.finish_with_ast_node(block, &[expr_exit]);
    }

    fn visit_let_decl(&mut self, let_decl: &PsiNode<RsLetDecl>) {
        let db = self.db;
        let syntax = let_decl.syntax_node(db);
        let pred = self.pred();
        let init_exit = self.process(let_decl.expr(db).as_ref(), pred);
        let exit = self.process(psi(syntax.pat()).as_ref(), init_exit);

        match syntax.let_else_branch() {
            Some(else_branch) => {
                let else_branch_exit = self.process(psi(else_branch.block()).as_ref(), init_exit);
                self.finish_with_ast_node(let_decl, &[exit, else_branch_exit]);
            }
            None => self.finish_with_ast_node(let_decl, &[exit]),
        }
    }

    fn visit_let_expr(&mut self, let_expr: &PsiNode<RsLetExpr>) {
        let db = self.db;
        let pred = self.pred();
        let init_exit = self.process(let_expr.expr(db).as_ref(), pred);
        let exit = self.process(psi(let_expr.syntax_node(db).pat()).as_ref(), init_exit);
        self.finish_with_ast_node(let_expr, &[exit]);
    }

    fn visit_named_field_decl(&mut self, _field_decl: &PsiNode<RsNamedFieldDecl>) {
        let pred = self.pred();
        self.finish_with(pred);
    }

    fn visit_label_decl(&mut self, _label_decl: &PsiNode<RsLabelDecl>) {
        let pred = self.pred();
        self.finish_with(pred);
    }

    fn visit_expr_stmt(&mut self, expr_stmt: &PsiNode<RsExprStmt>) {
        let pred = self.pred();
        let expr_exit = self.process(expr_stmt.expr(self.db).as_ref(), pred);
        self.finish_with_ast_node(expr_stmt, &[expr_exit]);
    }

    fn visit_pat_ident(&mut self, pat_ident: &PsiNode<RsPatIdent>) {
        let syntax = pat_ident.syntax_node(self.db);
        let pred = self.pred();
        let sub_pat_exit = self.process(psi(syntax.pat()).as_ref(), pred);
        let binding_exit = self.process(psi(syntax.pat_binding()).as_ref(), sub_pat_exit);
        self.finish_with_ast_node(pat_ident, &[binding_exit]);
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
        let pred = self.pred();
        let macro_call_exit = self.process(macro_expr.macro_call(self.db).as_ref(), pred);

        if macro_call_exit != pred && self.is_never(macro_expr) {
            self.finish_with_unreachable_node(Some(macro_call_exit));
        } else {
            self.finish_with(macro_call_exit);
        }
    }

    fn visit_macro_call(&mut self, macro_call: &PsiNode<RsMacroCall>) {
        let db = self.db;
        let pred = self.pred();
        let sub_exprs_exit = match macro_call.macro_argument_element(db) {
            Some(AnyRsElement::ExprMacroArgument(argument)) => {
                psi(argument.syntax_node(db).expr()).map(|expr| self.process(Some(&expr), pred))
            }
            Some(AnyRsElement::IncludeMacroArgument(argument)) => argument
                .expr(db)
                .map(|expr| self.process(Some(&expr), pred)),

            Some(AnyRsElement::ConcatMacroArgument(argument)) => {
                Some(self.process_all(&argument.expr_list(db), pred))
            }
            Some(AnyRsElement::EnvMacroArgument(argument)) => {
                Some(self.process_all(&argument.expr_list(db), pred))
            }
            Some(AnyRsElement::VecMacroArgument(argument)) => {
                let exprs = psis(argument.syntax_node(db).expr_list());
                Some(self.process_all(&exprs, pred))
            }

            Some(AnyRsElement::FormatMacroArgument(argument)) => match macro_call.expansion(db) {
                Some(expansion) => Some(self.process_all(&expansion.elements(), pred)),
                None => {
                    let exprs: Vec<_> = argument
                        .syntax_node(db)
                        .format_macro_arg_list()
                        .filter_map(|arg| arg.expr())
                        .map(PsiNode::new)
                        .collect();
                    Some(self.process_all(&exprs, pred))
                }
            },

            Some(AnyRsElement::AssertMacroArgument(argument)) => {
                let syntax = argument.syntax_node(db);
                let exprs: Vec<_> = syntax
                    .expr()
                    .into_iter()
                    .chain(syntax.format_macro_arg_list().filter_map(|arg| arg.expr()))
                    .map(PsiNode::new)
                    .collect();
                Some(self.process_all(&exprs, pred))
            }

            // TODO: Handle this case when type inference is implemented for `asm!` macro calls
            Some(AnyRsElement::AsmMacroArgument(_)) => None,

            Some(AnyRsElement::MacroArgument(_)) => macro_call
                .expansion(db)
                .map(|expansion| self.process_all(&expansion.elements(), pred)),

            None => None,

            Some(argument) => {
                tracing::error!("unexpected macro argument: {argument:?}");
                None
            }
        };

        let sub_elements_exit = match sub_exprs_exit {
            Some(exit) => exit,
            None => {
                let format_string =
                    format_macro_captures(db, macro_call).map(|(literal, _)| literal.syntax(db));
                let sub_paths_idents: Vec<_> = macro_call
                    .syntax(db)
                    .descendants()
                    .skip(1)
                    .filter(|node| {
                        RsPathExpr::can_cast(node.kind())
                            || RsMacroBodyIdent::can_cast(node.kind())
                            || Some(node) == format_string.as_ref()
                    })
                    .map(|node| PsiNode::new(RsNode::from(node)))
                    .collect();
                self.process_all(&sub_paths_idents, pred)
            }
        };

        self.finish_with_ast_node(macro_call, &[sub_elements_exit]);
    }

    fn visit_range_expr(&mut self, range_expr: &PsiNode<RsRangeExpr>) {
        let pred = self.pred();
        let exprs = optional(range_expr.expr_list(self.db));
        let exit = self.straight_line(range_expr, pred, &exprs);
        self.finish_with(exit);
    }

    fn visit_pat_tup(&mut self, pat_tup: &PsiNode<RsPatTup>) {
        let pats = psis(pat_tup.syntax_node(self.db).pat_list());
        let exit = self.process_sub_pats(pat_tup, &pats);
        self.finish_with(exit);
    }

    fn visit_pat_tuple_struct(&mut self, pat_tuple_struct: &PsiNode<RsPatTupleStruct>) {
        let pats = psis(pat_tuple_struct.syntax_node(self.db).pat_list());
        let exit = self.process_sub_pats(pat_tuple_struct, &pats);
        self.finish_with(exit);
    }

    fn visit_pat_struct(&mut self, pat_struct: &PsiNode<RsPatStruct>) {
        let pat_fields = psis(pat_struct.syntax_node(self.db).pat_field_list());
        let pred = self.pred();
        let pat_fields_exit = self.process_all(&pat_fields, pred);
        self.finish_with_ast_node(pat_struct, &[pat_fields_exit]);
    }

    fn visit_pat_field(&mut self, pat_field: &PsiNode<RsPatField>) {
        let syntax = pat_field.syntax_node(self.db);
        let pred = self.pred();
        let sub_pat_exit = match syntax.pat_field_full() {
            Some(pat_field_full) => self.process(psi(pat_field_full.pat()).as_ref(), pred),
            None => self.process(psi(syntax.pat_binding()).as_ref(), pred),
        };
        self.finish_with_ast_node(pat_field, &[sub_pat_exit]);
    }

    fn visit_pat_slice(&mut self, pat_slice: &PsiNode<RsPatSlice>) {
        let pats = psis(pat_slice.syntax_node(self.db).pat_list());
        let exit = self.process_sub_pats(pat_slice, &pats);
        self.finish_with(exit);
    }

    /// The alternatives of an or-pattern are matched on separate paths.
    fn visit_or_pat(&mut self, or_pat: &PsiNode<RsOrPat>) {
        let pred = self.pred();
        let exits: Vec<_> = psis(or_pat.syntax_node(self.db).pat_list())
            .iter()
            .map(|alternative| self.process(Some(alternative), pred))
            .collect();
        self.finish_with_ast_node(or_pat, &exits);
    }

    fn visit_block_expr(&mut self, block_expr: &PsiNode<RsBlockExpr>) {
        let db = self.db;
        let pred = self.pred();
        let label_declaration = block_expr.label_decl(db);
        let is_async = block_expr.is_async(db);
        let expr_exit = self.add_ast_node(block_expr, &[]);
        let block = block_expr.block(db);

        if label_declaration.is_some() {
            let block_scope = BlockScope {
                block_expr: block_expr.clone(),
                break_node: expr_exit,
            };
            self.with_block_scope(block_scope, |this| {
                let (stmts, tail_expr) = match &block {
                    Some(block) => (block.stmt_list(db), block.expanded_tail_expr(db)),
                    None => (Vec::new(), None),
                };
                let stmts_exit = this.process_all(&stmts, pred);
                let block_expr_exit = this.process(tail_expr.as_ref(), stmts_exit);
                this.add_contained_edge(block_expr_exit, expr_exit);
            });
        } else {
            let block_exit = self.process(block.as_ref(), pred);
            self.add_contained_edge(block_exit, expr_exit);
        }

        if is_async {
            self.add_contained_edge(pred, expr_exit);
        }
        self.finish_with(expr_exit);
    }

    fn visit_if_expr(&mut self, if_expr: &PsiNode<RsIfExpr>) {
        //
        //      [pred]             [pred]
        //        |                  |
        //        v 1                v 1
        //      [cond]             [cond]
        //        |                  |
        //       / \                / \
        //      /   \              /   \
        //     v 2   *            v 2   *
        //   [pats]? |          [pats]? |
        //     |     |            |     |
        //     v     v 3          v     |
        //   [then][else]       [then]  |
        //     |     |            |     |
        //     v 4   v 5          v 3   v 4
        //     [ifExpr]          [ifExpr]
        //
        let db = self.db;
        let syntax = if_expr.syntax_node(db);
        let pred = self.pred();
        let expr = psi(syntax.condition().and_then(|condition| condition.expr()));

        let (expr_exit, condition_pats_exit) =
            match expr.as_ref().and_then(|expr| expr.cast::<RsLetExpr>()) {
                Some(let_expr) => {
                    let expr_exit = self.process(let_expr.expr(db).as_ref(), pred);
                    let condition_pats_exit = self.process_condition_pats(&let_expr, expr_exit);
                    (expr_exit, condition_pats_exit)
                }
                None => {
                    let expr_exit = self.process(expr.as_ref(), pred);
                    (expr_exit, expr_exit)
                }
            };

        let then_exit = self.process(if_expr.block(db).as_ref(), condition_pats_exit);

        match syntax.else_branch() {
            Some(else_branch) => {
                let else_exit = match else_branch.block() {
                    Some(block) => self.process(Some(&PsiNode::new(block)), expr_exit),
                    None => self.process(psi(else_branch.if_expr()).as_ref(), expr_exit),
                };
                self.finish_with_ast_node(if_expr, &[then_exit, else_exit]);
            }
            None => self.finish_with_ast_node(if_expr, &[expr_exit, then_exit]),
        }
    }

    fn visit_while_expr(&mut self, while_expr: &PsiNode<RsWhileExpr>) {
        //
        //         [pred]
        //           |
        //           v 1
        //       [loopback] <--+ 5
        //           |         |
        //           v 2       |
        //   +-----[cond]      |
        //   |       |         |
        //   |       v         |
        //   |      [pat]?     |
        //   |       |         |
        //   |       v 4       |
        //   |     [body] -----+
        //   v 3
        // [whileExpr]
        //
        let db = self.db;
        let pred = self.pred();
        let loop_back = self.add_dummy_node(&[pred]);
        let while_expr_exit = self.add_ast_node(while_expr, &[]);
        let loop_scope = LoopScope {
            loop_: while_expr.clone().into(),
            continue_node: loop_back,
            break_node: while_expr_exit,
        };

        self.with_loop_scope(loop_scope, |this| {
            let syntax = while_expr.syntax_node(db);
            let expr = psi(syntax.condition().and_then(|condition| condition.expr()));

            let expr_exit = match expr.as_ref().and_then(|expr| expr.cast::<RsLetExpr>()) {
                Some(let_expr) => {
                    let expr_exit = this.process(let_expr.expr(db).as_ref(), loop_back);
                    this.add_contained_edge(expr_exit, while_expr_exit);
                    this.process_condition_pats(&let_expr, expr_exit)
                }
                None => {
                    let expr_exit = this.process(expr.as_ref(), loop_back);
                    this.add_contained_edge(expr_exit, while_expr_exit);
                    expr_exit
                }
            };

            let body_exit = this.process(while_expr.block(db).as_ref(), expr_exit);
            this.add_contained_edge(body_exit, loop_back);
        });

        self.finish_with(while_expr_exit);
    }

    fn visit_loop_expr(&mut self, loop_expr: &PsiNode<RsLoopExpr>) {
        //
        //     [pred]
        //       |
        //       v 1
        //   [loopback] <---+
        //       |      4   |
        //       v 3        |
        //     [body] ------+
        //
        //   [loopExpr] 2
        //
        let db = self.db;
        let pred = self.pred();
        let loop_back = self.add_dummy_node(&[pred]);
        let expr_exit = self.add_ast_node(loop_expr, &[]);
        let loop_scope = LoopScope {
            loop_: loop_expr.clone().into(),
            continue_node: loop_back,
            break_node: expr_exit,
        };

        self.with_loop_scope(loop_scope, |this| {
            let body_exit = this.process(loop_expr.block(db).as_ref(), loop_back);
            this.add_contained_edge(body_exit, loop_back);
        });

        self.add_termination_edge(loop_back);
        self.finish_with(expr_exit);
    }

    fn visit_for_expr(&mut self, for_expr: &PsiNode<RsForExpr>) {
        //
        //         [pred]
        //           |
        //           v 1
        //         [iter]
        //           |
        //           v 2
        //   +----[loopback]<-+ 5
        //   |        |         |
        //   |        v         |
        //   |      [pat]?      |
        //   |       |          |
        //   |       v 4        |
        //   |     [body] ------+
        //   v 3
        // [forExpr]
        //
        let db = self.db;
        let pred = self.pred();
        let expr_exit = self.add_ast_node(for_expr, &[]);
        let iter_expr_exit = self.process(for_expr.expr(db).as_ref(), pred);
        let loop_back = self.add_dummy_node(&[iter_expr_exit]);
        self.add_contained_edge(loop_back, expr_exit);

        let loop_scope = LoopScope {
            loop_: for_expr.clone().into(),
            continue_node: loop_back,
            break_node: expr_exit,
        };

        self.with_loop_scope(loop_scope, |this| {
            let pat = psi(for_expr.syntax_node(db).pat());
            let pat_exit = this.process(pat.as_ref(), loop_back);
            let body_exit = this.process(for_expr.block(db).as_ref(), pat_exit);
            this.add_contained_edge(body_exit, loop_back);
        });

        self.finish_with(expr_exit);
    }

    fn visit_binary_expr(&mut self, binary_expr: &PsiNode<RsBinaryExpr>) {
        let db = self.db;
        let pred = self.pred();
        let left = binary_expr.left(db);
        let right = binary_expr.right(db);

        if binary_expr.binary_op(db).is_some_and(|op| op.is_lazy(db)) {
            let left_exit = self.process(left.as_ref(), pred);
            let right_exit = self.process(right.as_ref(), left_exit);
            self.finish_with_ast_node(binary_expr, &[left_exit, right_exit]);
        } else if left
            .as_ref()
            .is_some_and(|left| left.type_(db).is_primitive())
        {
            let exit = self.straight_line(binary_expr, pred, &[left, right]);
            self.finish_with(exit);
        } else {
            let exit = self.process_call(binary_expr, left.as_ref(), &[right]);
            self.finish_with(exit);
        }
    }

    fn visit_ret_expr(&mut self, ret_expr: &PsiNode<RsRetExpr>) {
        let pred = self.pred();
        let value_exit = self.process(ret_expr.expr(self.db).as_ref(), pred);
        let return_exit = self.add_ast_node(ret_expr, &[value_exit]);
        self.add_returning_edge(return_exit);
        self.finish_with_unreachable_node(None);
    }

    fn visit_break_expr(&mut self, break_expr: &PsiNode<RsBreakExpr>) {
        let db = self.db;
        let pred = self.pred();
        let expr_exit = self.process(break_expr.expr(db).as_ref(), pred);
        let from_expr = as_expr(break_expr);
        let Some((target_scope, break_destination)) = self.find_scope_edge(
            &from_expr,
            break_expr.label(db).as_ref(),
            ScopeCFKind::Break,
        ) else {
            self.finish_with_unreachable_node(Some(expr_exit));
            return;
        };
        let break_exit = self.add_ast_node(break_expr, &[expr_exit]);
        self.add_exiting_edge(&from_expr, break_exit, &target_scope, break_destination);
        self.finish_with_unreachable_node(Some(break_exit));
    }

    fn visit_cont_expr(&mut self, cont_expr: &PsiNode<RsContExpr>) {
        let pred = self.pred();
        let cont_exit = self.add_ast_node(cont_expr, &[pred]);
        let from_expr = as_expr(cont_expr);
        let Some((target_scope, cont_destination)) = self.find_scope_edge(
            &from_expr,
            cont_expr.label(self.db).as_ref(),
            ScopeCFKind::Continue,
        ) else {
            self.finish_with_unreachable_node(Some(cont_exit));
            return;
        };
        self.add_exiting_edge(&from_expr, cont_exit, &target_scope, cont_destination);
        self.finish_with_unreachable_node(Some(cont_exit));
    }

    fn visit_array_expr(&mut self, array_expr: &PsiNode<RsArrayExpr>) {
        let pred = self.pred();
        let exprs = optional(array_expr.expr_list(self.db));
        let exit = self.straight_line(array_expr, pred, &exprs);
        self.finish_with(exit);
    }

    fn visit_call_expr(&mut self, call_expr: &PsiNode<RsCallExpr>) {
        let db = self.db;
        let args = value_arguments(call_expr.syntax_node(db).value_argument_list());
        let exit = self.process_call(call_expr, call_expr.expr(db).as_ref(), &args);
        self.finish_with(exit);
    }

    fn visit_index_expr(&mut self, index_expr: &PsiNode<RsIndexExpr>) {
        let mut exprs = index_expr.expr_list(self.db).into_iter();
        let base = exprs.next();
        let indices = optional(exprs);
        let exit = self.process_call(index_expr, base.as_ref(), &indices);
        self.finish_with(exit);
    }

    fn visit_unary_expr(&mut self, unary_expr: &PsiNode<RsUnaryExpr>) {
        let exit = self.process_call(unary_expr, unary_expr.expr(self.db).as_ref(), &[]);
        self.finish_with(exit);
    }

    fn visit_tuple_expr(&mut self, tuple_expr: &PsiNode<RsTupleExpr>) {
        let pred = self.pred();
        let exprs = optional(tuple_expr.expr_list(self.db));
        let exit = self.straight_line(tuple_expr, pred, &exprs);
        self.finish_with(exit);
    }

    fn visit_struct_literal(&mut self, struct_literal: &PsiNode<RsStructLiteral>) {
        let body = struct_literal.syntax_node(self.db).struct_literal_body();
        let fields = body
            .as_ref()
            .map(|body| psis(body.struct_literal_field_list()))
            .unwrap_or_default();
        let base = psi(body.and_then(|body| body.expr()));
        let pred = self.pred();
        let fields_exit = self.process_all(&fields, pred);
        let expr_exit = self.process(base.as_ref(), fields_exit);
        self.finish_with_ast_node(struct_literal, &[expr_exit]);
    }

    fn visit_struct_literal_field(&mut self, field: &PsiNode<RsStructLiteralField>) {
        let pred = self.pred();
        let expr = psi(field.syntax_node(self.db).expr());
        let expr_exit = self.process(expr.as_ref(), pred);
        self.finish_with_ast_node(field, &[expr_exit]);
    }

    fn visit_cast_expr(&mut self, cast_expr: &PsiNode<RsCastExpr>) {
        let pred = self.pred();
        let exit = self.straight_line(cast_expr, pred, &[cast_expr.expr(self.db)]);
        self.finish_with(exit);
    }

    fn visit_dot_expr(&mut self, dot_expr: &PsiNode<RsDotExpr>) {
        let db = self.db;
        let expr = dot_expr.expr(db);
        let exit = match dot_expr.syntax_node(db).method_call() {
            None => {
                let pred = self.pred();
                self.straight_line(dot_expr, pred, &[expr])
            }
            Some(method_call) => {
                let args = value_arguments(method_call.value_argument_list());
                self.process_call(dot_expr, expr.as_ref(), &args)
            }
        };
        self.finish_with(exit);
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
        let db = self.db;
        let pred = self.pred();
        let discriminant_exit = self.process(match_expr.expr(db).as_ref(), pred);
        let expr_exit = self.add_ast_node(match_expr, &[]);

        let mut prev_guards = Vec::new();

        let arms = match_expr.arms(db);
        if arms.is_empty() {
            // The only case where a match with no arms is valid is when the discriminant is
            // an empty type (!, empty enum etc), but the unreachability in this case is handled
            // by the type-based CFG analysis.
            // In all other cases no match arms mean only that the user hasn't typed them yet, so
            // we add a dummy edge to avoid breaking the CFG (otherwise everything after the match
            // would be unreachable).
            self.add_contained_edge(discriminant_exit, expr_exit);
        } else {
            for arm in &arms {
                let arm_exit = self.add_dummy_node(&[]);
                let syntax = arm.syntax_node(db);
                let guard = psi(syntax.match_arm_guard());

                #[allow(deprecated)]
                let pats = arm.pat_list(db);
                for pat in &pats {
                    let mut pat_exit = self.process(Some(pat), discriminant_exit);
                    if let Some(guard) = &guard {
                        let guard_start = self.add_dummy_node(&[pat_exit]);
                        pat_exit = self.process_guard(guard, &mut prev_guards, guard_start);
                    }
                    self.add_contained_edge(pat_exit, arm_exit);
                }

                let body_exit = self.process(psi(syntax.expr()).as_ref(), arm_exit);
                self.add_contained_edge(body_exit, expr_exit);
            }
        }

        self.finish_with(expr_exit);
    }

    fn visit_match_arm_guard(&mut self, guard: &PsiNode<RsMatchArmGuard>) {
        // TODO: support `if let guard` feature
        let pred = self.pred();
        let expr = psi(guard.syntax_node(self.db).expr());
        let condition_exit = self.process(expr.as_ref(), pred);
        self.finish_with_ast_node(guard, &[condition_exit]);
    }

    fn visit_paren_expr(&mut self, paren_expr: &PsiNode<RsParenExpr>) {
        let pred = self.pred();
        let expr_exit = self.process(paren_expr.expr(self.db).as_ref(), pred);
        self.finish_with_ast_node(paren_expr, &[expr_exit]);
    }

    fn visit_try_expr(&mut self, try_expr: &PsiNode<RsTryExpr>) {
        let pred = self.pred();
        let try_expr_exit = self.add_ast_node(try_expr, &[]);
        let expr_exit = self.process(try_expr.expr(self.db).as_ref(), pred);
        let check_expr = self.add_dummy_node(&[expr_exit]);
        self.add_returning_edge(check_expr);
        self.add_contained_edge(expr_exit, try_expr_exit);
        self.finish_with(try_expr_exit);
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
        let pred = self.pred();
        let expr_exit = self.process(lambda_expr.expr(self.db).as_ref(), pred);
        let lambda_expr_exit = self.add_ast_node(lambda_expr, &[expr_exit]);
        self.add_contained_edge(pred, lambda_expr_exit);
        self.finish_with(lambda_expr_exit);
    }

    fn visit_element(&mut self, _element: &AnyRsElement) {
        let pred = self.pred();
        self.finish_with(pred);
    }
}

fn any_element(element: &impl PsiElement) -> AnyRsElement {
    AnyRsElement::from_psi_node(element.psi())
        .expect("invariant: the CFG is built from Rust PSI elements")
}

fn as_expr<N: AstNode>(node: &PsiNode<N>) -> PsiNode<RsExpr> {
    node.cast()
        .expect("invariant: `break` and `continue` are expressions")
}

fn psi<N: AstNode>(node: Option<N>) -> Option<PsiNode<N>> {
    node.map(PsiNode::new)
}

fn psis<N: AstNode>(nodes: impl Iterator<Item = N>) -> Vec<PsiNode<N>> {
    nodes.map(PsiNode::new).collect()
}

fn optional<T>(items: impl IntoIterator<Item = T>) -> Vec<Option<T>> {
    items.into_iter().map(Some).collect()
}

fn value_arguments(arguments: Option<RsValueArgumentList>) -> Vec<Option<PsiNode<RsExpr>>> {
    arguments
        .map(|arguments| optional(psis(arguments.expr_list())))
        .unwrap_or_default()
}
