//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/borrowck/CheckLoans.kt

use rover_syntax::generated::nodes::{RsBlock, RsPat, RsPatBinding};

use crate::dfa::borrowck::{BorrowCheckContext, FlowedMoveData, LoanPath, Move};
use crate::dfa::{Cmt, ConsumeMode, Delegate, MatchMode, MutateMode};
use crate::psi::element::{AnyRsElement, FromPsiNode, PsiNode};

pub struct CheckLoanContext<'a, 'db> {
    bccx: &'a BorrowCheckContext<'db>,
    move_data: FlowedMoveData,
}

impl<'a, 'db> CheckLoanContext<'a, 'db> {
    pub fn new(bccx: &'a BorrowCheckContext<'db>, move_data: FlowedMoveData) -> Self {
        CheckLoanContext { bccx, move_data }
    }

    fn check_if_path_is_moved(&self, element: &AnyRsElement, loan_path: &LoanPath) {
        todo!()
    }

    fn is_inside_slice_destructing(&self, loan_path: &LoanPath, move_: &Move) -> bool {
        todo!()
    }

    pub fn check_loans(&mut self, body: &PsiNode<RsBlock>) {
        todo!()
    }

    /// Reports an error if assigning to `loan_path` will use a moved/uninitialized value.
    /// Mainly this is concerned with detecting derefs of uninitialized pointers.
    fn check_if_assigned_path_is_moved(&self, element: &AnyRsElement, loan_path: &LoanPath) {
        todo!()
    }

    fn consume_common(&self, element: &AnyRsElement, cmt: &Cmt) {
        todo!()
    }
}

impl Delegate for CheckLoanContext<'_, '_> {
    fn consume(&mut self, element: &AnyRsElement, cmt: &Cmt, mode: &ConsumeMode) {
        self.consume_common(element, cmt);
    }

    fn matched_pat(&mut self, pat: &PsiNode<RsPat>, cmt: &Cmt, mode: MatchMode) {}

    fn consume_pat(&mut self, pat: &PsiNode<RsPat>, cmt: &Cmt, mode: &ConsumeMode) {
        if let Some(element) = AnyRsElement::from_psi_node(pat.upcast()) {
            self.consume_common(&element, cmt);
        }
    }

    fn declaration_without_init(&mut self, binding: &PsiNode<RsPatBinding>) {}

    fn mutate(&mut self, assignment_element: &AnyRsElement, assignee_cmt: &Cmt, mode: MutateMode) {
        todo!()
    }

    fn use_element(&mut self, element: &AnyRsElement, cmt: &Cmt) {}
}
