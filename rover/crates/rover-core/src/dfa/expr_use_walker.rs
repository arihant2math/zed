//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/ExprUseWalker.kt

use rover_syntax::generated::nodes::{
    RsBlock, RsExpr, RsLetDecl, RsLetExpr, RsMacroBodyIdent, RsMacroCall, RsMatchArm, RsPat,
    RsPatBinding, RsPathExpr, RsStmt, RsStructLiteralField,
};

use crate::dfa::memory_categorization::{Cmt, MemoryCategorizationContext};
use crate::psi::element::{AnyRsElement, PsiNode};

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
pub enum MoveReason {
    DirectRefMove,
    PatBindingMove,
    CaptureMove,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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

    pub fn consume_body(&mut self, body: &PsiNode<RsBlock>) {
        todo!()
    }

    fn delegate_consume(&mut self, element: &AnyRsElement, cmt: &Cmt) {
        todo!()
    }

    fn consume_exprs(&mut self, exprs: &[PsiNode<RsExpr>]) {
        for expr in exprs {
            self.consume_expr(expr);
        }
    }

    fn consume_expr(&mut self, expr: &PsiNode<RsExpr>) {
        todo!()
    }

    fn use_path(&mut self, path_expr: &PsiNode<RsPathExpr>) {
        todo!()
    }

    fn use_all_paths(&mut self, element: &AnyRsElement) {
        todo!()
    }

    fn use_macro_body_ident(&mut self, ident: &PsiNode<RsMacroBodyIdent>) {
        todo!()
    }

    fn use_all_macro_body_idents(&mut self, element: &AnyRsElement) {
        todo!()
    }

    fn mutate_expr(
        &mut self,
        assignment_expr: &PsiNode<RsExpr>,
        expr: &PsiNode<RsExpr>,
        mode: MutateMode,
    ) {
        todo!()
    }

    fn select_from_expr(&mut self, expr: &PsiNode<RsExpr>) {
        todo!()
    }

    fn walk_expr(&mut self, expr: &PsiNode<RsExpr>) {
        todo!()
    }

    fn walk_callee(&mut self, callee: &PsiNode<RsExpr>) {
        todo!()
    }

    fn walk_macro_call(&mut self, macro_call: &PsiNode<RsMacroCall>) {
        todo!()
    }

    fn walk_stmt(&mut self, stmt: &PsiNode<RsStmt>) {
        todo!()
    }

    fn walk_let(&mut self, declaration: &PsiNode<RsLetDecl>) {
        todo!()
    }

    fn walk_let_expr(&mut self, let_expr: &PsiNode<RsLetExpr>) {
        todo!()
    }

    fn walk_block(&mut self, block: &PsiNode<RsBlock>) {
        todo!()
    }

    fn walk(&mut self, element: &AnyRsElement) {
        todo!()
    }

    fn walk_struct_expr(
        &mut self,
        fields: &[PsiNode<RsStructLiteralField>],
        with_expr: Option<&PsiNode<RsExpr>>,
    ) {
        todo!()
    }

    fn arm_move_mode(
        &mut self,
        discriminant_cmt: &Cmt,
        arm: &PsiNode<RsMatchArm>,
    ) -> TrackMatchMode {
        todo!()
    }

    fn walk_arm(&mut self, discriminant_cmt: &Cmt, arm: &PsiNode<RsMatchArm>, mode: MatchMode) {
        todo!()
    }

    fn walk_irrefutable_pat(&mut self, discriminant_cmt: &Cmt, pat: &PsiNode<RsPat>) {
        todo!()
    }

    /// Identifies any bindings within `pat` whether the overall pattern/match structure is a
    /// move, copy, or borrow
    fn determine_pat_move_mode(
        &mut self,
        discriminant_cmt: &Cmt,
        pat: &PsiNode<RsPat>,
        mode: TrackMatchMode,
    ) -> TrackMatchMode {
        todo!()
    }

    /// The core driver for walking a pattern; `match_mode` must be established up front, e.g.
    /// via [`Self::determine_pat_move_mode`] (see also [`Self::walk_irrefutable_pat`] for
    /// patterns that stand alone)
    fn walk_pat(&mut self, discriminant_cmt: &Cmt, pat: &PsiNode<RsPat>, match_mode: MatchMode) {
        todo!()
    }
}

pub fn copy_or_move(
    mc: &MemoryCategorizationContext<'_, '_>,
    cmt: &Cmt,
    move_reason: MoveReason,
) -> ConsumeMode {
    todo!()
}
