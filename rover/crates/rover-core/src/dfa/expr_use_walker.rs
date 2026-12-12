//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/ExprUseWalker.kt

use std::sync::Arc;

use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsBlock, RsExpr, RsFunction, RsLetDecl, RsLetExpr, RsMacroBodyIdent, RsMacroCall, RsMatchArm,
    RsOrPat, RsPat, RsPatBinding, RsPathExpr, RsStmt, RsStructLiteralField,
};

use crate::dfa::memory_categorization::{
    Categorization, Cmt, Interior, InteriorKind, MemoryCategorizationContext, MutabilityCategory,
};
use crate::macros::builtin::format_parser::{format_macro_captures, resolve_format_capture};
use crate::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode};
use crate::psi::ext::{
    RsBindingModeKind, RsBlockExt, RsElementExt, RsExprRsBinaryOpExt, RsFieldsOwnerExt,
    RsFunctionExt, RsIndexExprExt, RsLetExprExt, RsMacroCallExt, RsMatchArmExt, RsMatchExprExt,
    RsNamedElement, RsPatBindingExt, RsPossibleMacroCallExt, RsReferenceElementBase,
    RsStructLiteralFieldExt,
};
use crate::resolve::namespace::VALUES;
use crate::types::consts::const_::{AssignmentOp, BinaryOperator};
use crate::types::extensions::{
    ExtensionsRsExprExt, ExtensionsRsPatBindingExt, ExtensionsRsTypeReferenceExt,
};
use crate::types::infer::fold::FoldExt;
use crate::types::regions::region::Region;
use crate::types::ty::ty::{AnyRsStructOrEnumItemElement, Ty, TyKind};

pub trait Delegate {
    /// The value found at `cmt` is either copied or moved, depending on mode
    fn consume(&mut self, element: &AnyRsElement, cmt: &Cmt, mode: ConsumeMode);

    /// The value found at `cmt` has been determined to match the pattern `pat`, and its subparts
    /// are being copied or moved depending on `mode`.  Note that [`Delegate::matched_pat`] is
    /// called on all variant/structs in the pattern (i.e., the interior nodes of the pattern's
    /// tree structure) while [`Delegate::consume_pat`] is called on the binding identifiers in
    /// the pattern
    fn matched_pat(&mut self, pat: &PsiNode<RsPat>, cmt: &Cmt, mode: MatchMode);

    /// The value found at `cmt` is either copied or moved via the pattern binding `pat`,
    /// depending on mode
    fn consume_pat(&mut self, pat: &PsiNode<RsPat>, cmt: &Cmt, mode: ConsumeMode);

    /// The local variable `binding` is declared but not initialized
    fn declaration_without_init(&mut self, binding: &PsiNode<RsPatBinding>);

    /// The path at `assignee_cmt` is being assigned to
    fn mutate(&mut self, assignment_element: &AnyRsElement, assignee_cmt: &Cmt, mode: MutateMode);

    fn use_element(&mut self, element: &AnyRsElement, cmt: &Cmt);

    /// Whether by-value bindings of [`MatchMode::NonConsumingMatch`] patterns (e.g. `x` in
    /// `for x in xs {}`) are reported to [`Delegate::consume_pat`] as well. Only liveness
    /// analysis (`GatherLivenessContext`) needs them, as usages.
    fn consumes_non_consuming_pats(&self) -> bool {
        false
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConsumeMode {
    /// reference to `x` where `x` has a type that copies
    Copy,
    /// reference to `x` where x has a type that moves
    Move { reason: MoveReason },
}

impl ConsumeMode {
    pub fn match_mode(self) -> MatchMode {
        match self {
            ConsumeMode::Copy => MatchMode::CopyingMatch,
            ConsumeMode::Move { .. } => MatchMode::MovingMatch,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(clippy::enum_variant_names)]
pub enum MoveReason {
    DirectRefMove,
    PatBindingMove,
    CaptureMove,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(clippy::enum_variant_names)]
pub enum MatchMode {
    NonBindingMatch,
    BorrowingMatch,
    CopyingMatch,
    MovingMatch,
    NonConsumingMatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrackMatchMode {
    Unknown,
    Definite { mode: MatchMode },
    Conflicting,
}

impl TrackMatchMode {
    pub fn match_mode(self) -> MatchMode {
        match self {
            TrackMatchMode::Unknown => MatchMode::NonBindingMatch,
            TrackMatchMode::Definite { mode } => mode,
            TrackMatchMode::Conflicting => MatchMode::MovingMatch,
        }
    }

    pub fn least_upper_bound(self, mode: MatchMode) -> TrackMatchMode {
        match self {
            TrackMatchMode::Unknown => TrackMatchMode::Definite { mode },
            TrackMatchMode::Definite { mode: current } if current == mode => self,
            TrackMatchMode::Definite { .. } if mode == MatchMode::NonBindingMatch => self,
            TrackMatchMode::Definite {
                mode: MatchMode::NonBindingMatch,
            } => TrackMatchMode::Definite { mode },
            TrackMatchMode::Definite { .. } if mode == MatchMode::CopyingMatch => self,
            TrackMatchMode::Definite {
                mode: MatchMode::CopyingMatch,
            } => TrackMatchMode::Definite { mode },
            TrackMatchMode::Definite { .. } => TrackMatchMode::Conflicting,
            TrackMatchMode::Conflicting => self,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MutateMode {
    Init,
    /// e.g. `x = y`
    JustWrite,
    /// e.g. `x += y`
    WriteAndRead,
}

pub struct ExprUseWalker<'a, 'db, D: Delegate> {
    delegate: &'a mut D,
    mc: MemoryCategorizationContext<'a, 'db>,
}

impl<'a, 'db, D: Delegate> ExprUseWalker<'a, 'db, D> {
    pub fn new(delegate: &'a mut D, mc: MemoryCategorizationContext<'a, 'db>) -> Self {
        ExprUseWalker { delegate, mc }
    }

    fn db(&self) -> &'db RoverDb {
        self.mc.lookup.db()
    }

    pub fn consume_body(&mut self, body: &PsiNode<RsBlock>) {
        let db = self.db();
        let Some(function) = body.parent(db).and_then(|it| it.cast::<RsFunction>()) else {
            return;
        };

        for parameter in function.value_parameters(db) {
            let Some(parameter_type) = parameter
                .type_reference(db)
                .map(|it| it.norm_type_impl_lookup(db, self.mc.lookup))
            else {
                continue;
            };
            let Some(parameter_pat) = parameter.syntax_node(db).pat().map(PsiNode::new) else {
                continue;
            };

            let parameter_cmt = self.mc.process_rvalue_rs_element(
                parameter.into(),
                Region::ReUnknown,
                parameter_type,
            );

            self.walk_irrefutable_pat(&parameter_cmt, &parameter_pat);
        }

        self.walk_block(body);
    }

    fn delegate_consume(&mut self, element: &AnyRsElement, cmt: &Cmt) {
        let mode = copy_or_move(&self.mc, cmt, MoveReason::DirectRefMove);
        self.delegate.consume(element, cmt, mode);
    }

    fn consume_exprs(&mut self, exprs: &[PsiNode<RsExpr>]) {
        for expr in exprs {
            self.consume_expr(expr);
        }
    }

    fn consume_expr(&mut self, expr: &PsiNode<RsExpr>) {
        let cmt = self.mc.process_expr(expr);
        self.delegate_consume(&element(expr), &cmt);
        self.walk_expr(expr);
    }

    fn use_path(&mut self, path_expr: &PsiNode<RsPathExpr>) {
        let expr = path_expr
            .cast::<RsExpr>()
            .expect("invariant: a path expression is an expression");
        let cmt = self.mc.process_expr(&expr);
        self.delegate.use_element(&path_expr.clone().into(), &cmt);
    }

    fn use_all_paths(&mut self, element: &AnyRsElement) {
        if let AnyRsElement::PathExpr(path_expr) = element {
            self.use_path(path_expr);
        }
        for path in element.descendants_of_type::<PsiNode<RsPathExpr>>(self.db()) {
            self.use_path(&path);
        }
    }

    fn use_macro_body_ident(&mut self, ident: &PsiNode<RsMacroBodyIdent>) {
        let db = self.db();
        let Some(declaration) = ident
            .reference_name(db)
            .and_then(|name| ident.find_in_scope(db, &name, VALUES))
            .and_then(|it| it.cast::<PsiNode<RsPatBinding>>())
        else {
            return;
        };

        let mutability = declaration.mutability(db);
        let type_ = declaration.type_(db);
        let cmt = Cmt::new(
            ident.clone().into(),
            Some(Categorization::Local {
                declaration: declaration.into(),
            }),
            MutabilityCategory::from_mutability(mutability),
            type_,
        );
        self.delegate.use_element(&ident.clone().into(), &cmt);
    }

    /// Uses the local variables captured by the format string of `macro_call`, which is not
    /// expanded.
    fn use_format_captures(&mut self, macro_call: &PsiNode<RsMacroCall>) {
        let db = self.db();
        let Some((literal, captures)) = format_macro_captures(db, macro_call) else {
            return;
        };
        let element: AnyRsElement = literal.clone().into();
        for capture in captures {
            let Some(declaration) = resolve_format_capture(db, &literal, &capture.name)
                .and_then(|it| it.cast::<PsiNode<RsPatBinding>>())
            else {
                continue;
            };
            let mutability = declaration.mutability(db);
            let type_ = declaration.type_(db);
            let cmt = Cmt::new(
                element.clone(),
                Some(Categorization::Local {
                    declaration: declaration.into(),
                }),
                MutabilityCategory::from_mutability(mutability),
                type_,
            );
            self.delegate.use_element(&element, &cmt);
        }
    }

    fn use_all_macro_body_idents(&mut self, element: &AnyRsElement) {
        let idents = element.descendants_of_type::<PsiNode<RsMacroBodyIdent>>(self.db());
        for ident in &idents {
            self.use_macro_body_ident(ident);
        }
    }

    fn mutate_expr(
        &mut self,
        assignment_expr: &PsiNode<RsExpr>,
        expr: &PsiNode<RsExpr>,
        mode: MutateMode,
    ) {
        let cmt = self.mc.process_expr(expr);
        self.delegate.mutate(&element(assignment_expr), &cmt, mode);
        self.walk_expr(expr);
    }

    /// Writes the places of the assignee of an assignment, which may destructure the value:
    /// `a` and `s.f` in `(a, [_, s.f], ..) = value`.
    fn mutate_assignee(&mut self, assignment_expr: &PsiNode<RsExpr>, assignee: &PsiNode<RsExpr>) {
        let db = self.db();
        match element(assignee) {
            AnyRsElement::TupleExpr(expr) => {
                for item in expr.expr_list(db) {
                    self.mutate_assignee(assignment_expr, &item);
                }
            }
            AnyRsElement::ArrayExpr(expr) => {
                for item in expr.expr_list(db) {
                    self.mutate_assignee(assignment_expr, &item);
                }
            }
            AnyRsElement::CallExpr(expr) => {
                let args = expr
                    .syntax_node(db)
                    .value_argument_list()
                    .map(|it| it.expr_list().map(PsiNode::new).collect::<Vec<_>>())
                    .unwrap_or_default();
                for arg in &args {
                    self.mutate_assignee(assignment_expr, arg);
                }
            }
            AnyRsElement::StructLiteral(expr) => {
                let Some(body) = expr.syntax_node(db).struct_literal_body() else {
                    return;
                };
                for field in body.struct_literal_field_list().map(PsiNode::new) {
                    let syntax = field.syntax_node(db);
                    if let Some(value) = syntax.expr() {
                        self.mutate_assignee(assignment_expr, &PsiNode::new(value));
                    } else if let Some(binding) = field.resolve_to_binding(db) {
                        let cmt = Cmt::new(
                            field.clone().into(),
                            Some(Categorization::Local {
                                declaration: binding.clone().into(),
                            }),
                            MutabilityCategory::from_mutability(binding.mutability(db)),
                            binding.type_(db),
                        );
                        self.delegate.mutate(
                            &element(assignment_expr),
                            &cmt,
                            MutateMode::JustWrite,
                        );
                    }
                }
            }
            AnyRsElement::ParenExpr(expr) => {
                if let Some(inner) = expr.expr(db) {
                    self.mutate_assignee(assignment_expr, &inner);
                }
            }
            // `_` and the rest `..` of tuple and slice patterns
            AnyRsElement::UnderscoreExpr(_) | AnyRsElement::RangeExpr(_) => {}
            _ => self.mutate_expr(assignment_expr, assignee, MutateMode::JustWrite),
        }
    }

    fn select_from_expr(&mut self, expr: &PsiNode<RsExpr>) {
        self.walk_expr(expr);
        self.use_all_paths(&element(expr));
    }

    fn walk_expr(&mut self, expr: &PsiNode<RsExpr>) {
        let db = self.db();
        match element(expr) {
            AnyRsElement::UnaryExpr(expr) => {
                let Some(base) = expr.expr(db) else {
                    return;
                };
                let unary = expr.syntax_node(db);
                if unary.mul().is_some() || unary.and().is_some() {
                    // `*foo`, `&foo`
                    self.select_from_expr(&base);
                } else {
                    // `-foo`, `!foo`, ...
                    self.consume_expr(&base);
                }
            }

            AnyRsElement::DotExpr(expr) => {
                let Some(base) = expr.expr(db) else {
                    return;
                };
                let dot = expr.syntax_node(db);
                if dot.field_lookup().is_some() {
                    self.select_from_expr(&base);
                } else if let Some(method_call) = dot.method_call() {
                    self.select_from_expr(&base);
                    let args = method_call
                        .value_argument_list()
                        .map(|it| it.expr_list().map(PsiNode::new).collect::<Vec<_>>())
                        .unwrap_or_default();
                    self.consume_exprs(&args);
                }
            }

            AnyRsElement::IndexExpr(expr) => {
                self.select_from_expr(&expr.container_expr(db));
                if let Some(index) = expr.index_expr(db) {
                    self.consume_expr(&index);
                }
            }

            AnyRsElement::CallExpr(expr) => {
                if let Some(callee) = expr.expr(db) {
                    self.walk_callee(&callee);
                }
                let args = expr
                    .syntax_node(db)
                    .value_argument_list()
                    .map(|it| it.expr_list().map(PsiNode::new).collect::<Vec<_>>())
                    .unwrap_or_default();
                self.consume_exprs(&args);
            }

            AnyRsElement::StructLiteral(expr) => {
                let Some(body) = expr.syntax_node(db).struct_literal_body() else {
                    return;
                };
                let fields = body
                    .struct_literal_field_list()
                    .map(PsiNode::new)
                    .collect::<Vec<_>>();
                let with_expr = body.expr().map(PsiNode::new);
                self.walk_struct_expr(&fields, with_expr.as_ref());
            }

            AnyRsElement::TupleExpr(expr) => self.consume_exprs(&expr.expr_list(db)),

            AnyRsElement::IfExpr(expr) => {
                let if_expr = expr.syntax_node(db);
                if let Some(condition) = if_expr.condition().and_then(|it| it.expr()) {
                    self.walk_expr(&PsiNode::new(condition));
                }
                if let Some(block) = expr.block(db) {
                    self.walk_block(&block);
                }
                let else_branch = if_expr.else_branch();
                if let Some(else_if) = else_branch.as_ref().and_then(|it| it.if_expr()) {
                    self.walk_expr(&PsiNode::new(RsExpr::IfExpr(else_if)));
                }
                if let Some(block) = else_branch.and_then(|it| it.block()) {
                    self.walk_block(&PsiNode::new(block));
                }
            }

            AnyRsElement::MatchExpr(expr) => {
                let Some(discriminant) = expr.expr(db) else {
                    return;
                };
                let discriminant_cmt = self.mc.process_expr(&discriminant);

                self.select_from_expr(&discriminant);

                for arm in expr.arms(db) {
                    let mode = self.arm_move_mode(&discriminant_cmt, &arm).match_mode();
                    self.walk_arm(&discriminant_cmt, &arm, mode);
                }
            }

            AnyRsElement::ArrayExpr(expr) => self.consume_exprs(&expr.expr_list(db)),

            AnyRsElement::LoopExpr(expr) => {
                if let Some(block) = expr.block(db) {
                    self.walk_block(&block);
                }
            }

            AnyRsElement::WhileExpr(expr) => {
                if let Some(condition) = expr.syntax_node(db).condition().and_then(|it| it.expr()) {
                    self.walk_expr(&PsiNode::new(condition));
                }
                if let Some(block) = expr.block(db) {
                    self.walk_block(&block);
                }
            }

            AnyRsElement::ForExpr(expr) => {
                let init = expr.expr(db);
                let pat = expr.syntax_node(db).pat().map(PsiNode::new);
                if let (Some(init), Some(pat)) = (init, pat) {
                    self.walk_expr(&init);
                    let init_cmt = self.mc.process_expr(&init);
                    self.walk_pat(&init_cmt, &pat, MatchMode::NonConsumingMatch);
                }
                if let Some(block) = expr.block(db) {
                    self.walk_block(&block);
                }
            }

            AnyRsElement::BinaryExpr(binary) => {
                let (Some(left), Some(right)) = (binary.left(db), binary.right(db)) else {
                    return;
                };
                let operator_type = binary.binary_op(db).map(|it| it.operator_type(db));
                match operator_type {
                    Some(BinaryOperator::Assignment(AssignmentOp::ArithmeticAssignment(_))) => {
                        self.mutate_expr(expr, &left, MutateMode::WriteAndRead)
                    }
                    Some(BinaryOperator::Assignment(AssignmentOp::Eq)) => {
                        self.mutate_assignee(expr, &left)
                    }
                    _ => self.consume_expr(&left),
                }
                self.consume_expr(&right);
            }

            AnyRsElement::LambdaExpr(expr) => {
                if let Some(body) = expr.expr(db) {
                    self.walk_expr(&body);
                }
            }

            AnyRsElement::BlockExpr(expr) => {
                if let Some(block) = expr.block(db) {
                    self.walk_block(&block);
                }
            }

            AnyRsElement::BreakExpr(expr) => {
                if let Some(value) = expr.expr(db) {
                    self.consume_expr(&value);
                }
            }

            AnyRsElement::RetExpr(expr) => {
                if let Some(value) = expr.expr(db) {
                    self.consume_expr(&value);
                }
            }

            AnyRsElement::CastExpr(expr) => {
                if let Some(value) = expr.expr(db) {
                    self.consume_expr(&value);
                }
            }

            AnyRsElement::ParenExpr(expr) => {
                if let Some(inner) = expr.expr(db) {
                    self.walk_expr(&inner);
                }
            }

            AnyRsElement::TryExpr(expr) => {
                if let Some(inner) = expr.expr(db) {
                    self.walk_expr(&inner);
                }
            }

            AnyRsElement::MacroExpr(expr) => {
                if let Some(macro_call) = expr.macro_call(db) {
                    self.walk_macro_call(&macro_call);
                }
            }

            AnyRsElement::PathExpr(expr) => self.use_path(&expr),

            AnyRsElement::RangeExpr(expr) => {
                for it in expr.expr_list(db) {
                    self.walk_expr(&it);
                }
            }

            AnyRsElement::LetExpr(expr) => self.walk_let_expr(&expr),

            _ => {}
        }
    }

    fn walk_callee(&mut self, callee: &PsiNode<RsExpr>) {
        let is_function = matches!(
            callee.type_(self.db()).kind(),
            TyKind::FunctionDef(_) | TyKind::FunctionPointer(_) | TyKind::Closure(_)
        );
        if is_function {
            self.consume_expr(callee);
        } else {
            self.use_all_paths(&element(callee));
        }
    }

    fn walk_macro_call(&mut self, macro_call: &PsiNode<RsMacroCall>) {
        let db = self.db();
        let Some(argument) = macro_call.macro_argument_element(db) else {
            self.use_all_macro_body_idents(&macro_call.clone().into());
            return;
        };
        match argument {
            AnyRsElement::ExprMacroArgument(argument) => {
                if let Some(expr) = argument.syntax_node(db).expr() {
                    self.walk_expr(&PsiNode::new(expr));
                }
            }
            AnyRsElement::IncludeMacroArgument(argument) => {
                if let Some(expr) = argument.expr(db) {
                    self.walk_expr(&expr);
                }
            }

            AnyRsElement::ConcatMacroArgument(argument) => {
                for expr in argument.expr_list(db) {
                    self.walk_expr(&expr);
                }
            }
            AnyRsElement::EnvMacroArgument(argument) => {
                for expr in argument.expr_list(db) {
                    self.walk_expr(&expr);
                }
            }
            AnyRsElement::VecMacroArgument(argument) => {
                let exprs = argument.syntax_node(db).expr_list().collect::<Vec<_>>();
                for expr in exprs {
                    self.walk_expr(&PsiNode::new(expr));
                }
            }

            AnyRsElement::FormatMacroArgument(argument) => {
                if let Some(expansion) = macro_call.expansion(db) {
                    for expanded_element in expansion.elements() {
                        self.walk(&expanded_element.into());
                    }
                } else {
                    let args = argument
                        .syntax_node(db)
                        .format_macro_arg_list()
                        .collect::<Vec<_>>();
                    for expr in args.iter().filter_map(|it| it.expr()) {
                        self.walk_expr(&PsiNode::new(expr));
                    }
                    self.use_format_captures(macro_call);
                }
            }
            AnyRsElement::AssertMacroArgument(argument) => {
                let argument = argument.syntax_node(db);
                if let Some(expr) = argument.expr() {
                    self.walk_expr(&PsiNode::new(expr));
                }
                let args = argument.format_macro_arg_list().collect::<Vec<_>>();
                for expr in args.iter().filter_map(|it| it.expr()) {
                    self.walk_expr(&PsiNode::new(expr));
                }
                self.use_format_captures(macro_call);
            }
            // Type inference is not implemented for `asm!` macro calls, so they are skipped
            AnyRsElement::AsmMacroArgument(_) => {}

            AnyRsElement::MacroArgument(_) => {
                if let Some(expansion) = macro_call.expansion(db) {
                    for expanded_element in expansion.elements() {
                        self.walk(&expanded_element.into());
                    }
                } else {
                    let element = AnyRsElement::from(macro_call.clone());
                    self.use_all_paths(&element);
                    self.use_all_macro_body_idents(&element);
                    self.use_format_captures(macro_call);
                }
            }

            argument => tracing::error!("unexpected macro argument: {argument:?}"),
        }
    }

    fn walk_stmt(&mut self, stmt: &PsiNode<RsStmt>) {
        match element(stmt) {
            AnyRsElement::LetDecl(declaration) => self.walk_let(&declaration),
            AnyRsElement::ExprStmt(stmt) => {
                if let Some(expr) = stmt.expr(self.db()) {
                    self.consume_expr(&expr);
                }
            }
            _ => {}
        }
    }

    fn walk_let(&mut self, declaration: &PsiNode<RsLetDecl>) {
        let db = self.db();
        let init = declaration.expr(db);
        let syntax = declaration.syntax_node(db);
        if let Some(pat) = syntax.pat().map(PsiNode::new) {
            if let Some(init) = init {
                self.walk_expr(&init);
                let init_cmt = self.mc.process_expr(&init);
                self.walk_irrefutable_pat(&init_cmt, &pat);
            } else {
                for binding in pat.descendants_of_type::<PsiNode<RsPatBinding>>(db) {
                    self.delegate.declaration_without_init(&binding);
                }
            }
        }
        if let Some(block) = syntax.let_else_branch().and_then(|it| it.block()) {
            self.walk_block(&PsiNode::new(block));
        }
    }

    #[allow(deprecated)]
    fn walk_let_expr(&mut self, let_expr: &PsiNode<RsLetExpr>) {
        let db = self.db();
        let Some(init) = let_expr.expr(db) else {
            return;
        };
        self.walk_expr(&init);
        let init_cmt = self.mc.process_expr(&init);
        for pat in let_expr.pat_list(db).unwrap_or_default() {
            self.walk_irrefutable_pat(&init_cmt, &pat);
        }
    }

    fn walk_block(&mut self, block: &PsiNode<RsBlock>) {
        let expanded = block.expanded_stmts_and_tail_expr(self.db());
        let (expanded_stmts, tail_expr) = &*expanded;
        for stmt in expanded_stmts {
            self.walk_stmt(stmt);
        }

        if let Some(tail_expr) = tail_expr {
            self.consume_expr(tail_expr);
        }
    }

    fn walk(&mut self, element: &AnyRsElement) {
        if let Some(stmt) = element.cast::<PsiNode<RsStmt>>() {
            self.walk_stmt(&stmt);
        } else if let Some(expr) = element.cast::<PsiNode<RsExpr>>() {
            self.walk_expr(&expr);
        } else if let AnyRsElement::MacroCall(macro_call) = element {
            self.walk_macro_call(macro_call);
        }
    }

    fn walk_struct_expr(
        &mut self,
        fields: &[PsiNode<RsStructLiteralField>],
        with_expr: Option<&PsiNode<RsExpr>>,
    ) {
        let db = self.db();
        for field in fields {
            let syntax = field.syntax_node(db);
            if let Some(expr) = syntax.expr() {
                self.consume_expr(&PsiNode::new(expr));
            } else if syntax.identifier().is_some() {
                let Some(binding) = field.resolve_to_binding(db) else {
                    continue;
                };
                let mutability = binding.mutability(db);
                let type_ = binding.type_(db);
                let cmt = Cmt::new(
                    field.clone().into(),
                    Some(Categorization::Local {
                        declaration: binding.into(),
                    }),
                    MutabilityCategory::from_mutability(mutability),
                    type_,
                );
                self.delegate_consume(&field.clone().into(), &cmt);
            }
        }

        // With base expr, e.g. `S { x, ..s }`
        let Some(with_expr) = with_expr else {
            return;
        };
        let with_cmt = self.mc.process_expr(with_expr);
        if let TyKind::Adt(with_type) = with_cmt.ty.kind() {
            let with_fields = match &with_type.item {
                AnyRsStructOrEnumItemElement::StructItem(item) => item.named_fields(db),
                AnyRsStructOrEnumItemElement::EnumItem(_) => Vec::new(),
            };
            let type_parameter_values = with_type.type_parameter_values(db);
            let mentioned_names = fields
                .iter()
                .map(|it| it.reference_name(db))
                .collect::<Vec<_>>();
            for with_field in with_fields {
                let with_field_name = with_field.name(db);
                // Consume only needed (not mentioned before) fields of `with_expr`
                if mentioned_names.contains(&with_field_name) {
                    continue;
                }
                let raw_with_field_type = with_field
                    .type_reference(db)
                    .map(|it| it.norm_type_impl_lookup(db, self.mc.lookup))
                    .unwrap_or_else(Ty::unknown);
                let with_field_type =
                    raw_with_field_type.substitute_or_unknown(&type_parameter_values);
                let interior = Interior {
                    cmt: Arc::new(with_cmt.clone()),
                    kind: InteriorKind::Field {
                        name: with_field_name,
                    },
                };
                let field_cmt = Cmt::new(
                    element(with_expr),
                    Some(Categorization::Interior(interior)),
                    with_cmt.mutability_category.inherit(),
                    with_field_type,
                );
                self.delegate_consume(&element(with_expr), &field_cmt);
            }
        }
        self.walk_expr(with_expr);
    }

    #[allow(deprecated)]
    fn arm_move_mode(
        &mut self,
        discriminant_cmt: &Cmt,
        arm: &PsiNode<RsMatchArm>,
    ) -> TrackMatchMode {
        let mut mode = TrackMatchMode::Unknown;
        for pat in arm.pat_list(self.db()) {
            mode = self.determine_pat_move_mode(discriminant_cmt, &pat, mode);
        }
        mode
    }

    #[allow(deprecated)]
    fn walk_arm(&mut self, discriminant_cmt: &Cmt, arm: &PsiNode<RsMatchArm>, mode: MatchMode) {
        let db = self.db();
        for pat in arm.pat_list(db) {
            self.walk_pat(discriminant_cmt, &pat, mode);
        }
        let syntax = arm.syntax_node(db);
        if let Some(guard) = syntax.match_arm_guard().and_then(|it| it.expr()) {
            self.consume_expr(&PsiNode::new(guard));
        }
        if let Some(expr) = syntax.expr() {
            self.consume_expr(&PsiNode::new(expr));
        }
    }

    fn walk_irrefutable_pat(&mut self, discriminant_cmt: &Cmt, pat: &PsiNode<RsPat>) {
        let mode = self.determine_pat_move_mode(discriminant_cmt, pat, TrackMatchMode::Unknown);
        self.walk_pat(discriminant_cmt, pat, mode.match_mode());
    }

    /// Identifies any bindings within `pat` whether the overall pattern/match structure is a
    /// move, copy, or borrow
    fn determine_pat_move_mode(
        &mut self,
        discriminant_cmt: &Cmt,
        pat: &PsiNode<RsPat>,
        mode: TrackMatchMode,
    ) -> TrackMatchMode {
        let db = self.db();
        let mc = &self.mc;
        let mut new_mode = mode;
        mc.walk_pat(discriminant_cmt, pat, &mut |sub_pat_cmt, _, binding| {
            new_mode = match binding.binding_kind(db) {
                RsBindingModeKind::BindByReference(_) => {
                    new_mode.least_upper_bound(MatchMode::BorrowingMatch)
                }
                RsBindingModeKind::BindByValue(_) => new_mode.least_upper_bound(
                    copy_or_move(mc, sub_pat_cmt, MoveReason::PatBindingMove).match_mode(),
                ),
            };
        });
        new_mode
    }

    /// The core driver for walking a pattern; `match_mode` must be established up front, e.g.
    /// via [`Self::determine_pat_move_mode`] (see also [`Self::walk_irrefutable_pat`] for
    /// patterns that stand alone)
    fn walk_pat(&mut self, discriminant_cmt: &Cmt, pat: &PsiNode<RsPat>, match_mode: MatchMode) {
        let db = self.db();
        let mc = &self.mc;
        let delegate = &mut *self.delegate;
        mc.walk_pat(
            discriminant_cmt,
            pat,
            &mut |sub_pat_cmt, sub_pat, binding| {
                let mutability_category =
                    MutabilityCategory::from_mutability(binding.mutability(db));
                let declaration = or_pattern_declaration(db, binding);
                let binding_cmt = Cmt::new(
                    binding.clone().into(),
                    Some(Categorization::Local {
                        declaration: declaration.into(),
                    }),
                    mutability_category,
                    binding.type_(db),
                );

                // Each match binding is effectively an assignment to the binding being produced.
                delegate.mutate(&element(sub_pat), &binding_cmt, MutateMode::Init);

                // It is also a borrow or copy/move of the value being matched.
                if let RsBindingModeKind::BindByValue(_) = binding.binding_kind(db) {
                    // In case of `NonConsumingMatch` (e.g. `for x in xs {}`), the pat should not be
                    // consumed as copy/move, but should be consumed as usage
                    if match_mode != MatchMode::NonConsumingMatch
                        || delegate.consumes_non_consuming_pats()
                    {
                        let mode = copy_or_move(mc, sub_pat_cmt, MoveReason::PatBindingMove);
                        delegate.consume_pat(sub_pat, sub_pat_cmt, mode);
                    }
                }
            },
        );
    }
}

/// The binding of an or-pattern that the uses of `binding` resolve to: the binding of the same
/// name in the first alternative. Every alternative initializes this binding.
fn or_pattern_declaration(db: &RoverDb, binding: &PsiNode<RsPatBinding>) -> PsiNode<RsPatBinding> {
    let outermost_or_pat = binding
        .ancestors(db)
        .skip(1)
        .take_while(|it| RsPat::can_cast(it.raw_kind()))
        .filter_map(|it| it.cast::<RsOrPat>())
        .last();
    let Some(first_alternative) =
        outermost_or_pat.and_then(|it| it.syntax_node(db).pat_list().next())
    else {
        return binding.clone();
    };
    let name = binding.name(db);
    PsiNode::new(first_alternative)
        .descendants_of_type::<PsiNode<RsPatBinding>>(db)
        .into_iter()
        .find(|it| it.name(db) == name)
        .unwrap_or_else(|| binding.clone())
}

pub fn copy_or_move(
    mc: &MemoryCategorizationContext<'_, '_>,
    cmt: &Cmt,
    move_reason: MoveReason,
) -> ConsumeMode {
    if cmt.ty.is_moves_by_default(mc.lookup) {
        ConsumeMode::Move {
            reason: move_reason,
        }
    } else {
        ConsumeMode::Copy
    }
}

fn element<N: AstNode>(node: &PsiNode<N>) -> AnyRsElement {
    AnyRsElement::from_psi_node(node.upcast())
        .expect("invariant: every Rust PSI element is an AnyRsElement")
}
