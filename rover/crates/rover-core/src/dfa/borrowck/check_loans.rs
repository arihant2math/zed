//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/borrowck/CheckLoans.kt

use rover_syntax::generated::nodes::{RsBlock, RsPat, RsPatBinding, RsPatSlice};

use crate::dfa::borrowck::gather_loans::GatherMovesTyExt;
use crate::dfa::borrowck::{
    BorrowCheckContext, FlowedMoveData, InteriorKind, LoanPath, LoanPathElement, LoanPathKind, Move,
};
use crate::dfa::{
    Cmt, ConsumeMode, Delegate, ExprUseWalker, MatchMode, MemoryCategorizationContext, MutateMode,
};
use crate::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode};

pub struct CheckLoanContext<'a, 'db> {
    bccx: &'a BorrowCheckContext<'db>,
    move_data: FlowedMoveData,
}

impl<'a, 'db> CheckLoanContext<'a, 'db> {
    pub fn new(bccx: &'a BorrowCheckContext<'db>, move_data: FlowedMoveData) -> Self {
        CheckLoanContext { bccx, move_data }
    }

    fn check_if_path_is_moved(&self, element: &AnyRsElement, loan_path: &LoanPath) {
        self.move_data.each_move_of(element, loan_path, |move_, _| {
            if self.is_inside_slice_destructing(loan_path, move_) {
                // It's permitted to move multiple times inside one slice destructing
                // e.g. `let [a, b, c] = arr`
                true
            } else {
                self.bccx.report_use_of_moved_value(loan_path, move_);
                false
            }
        });
    }

    fn is_inside_slice_destructing(&self, loan_path: &LoanPath, move_: &Move) -> bool {
        matches!(loan_path.element, AnyRsElement::PatSlice(_))
            && move_
                .element
                .ancestor_or_self::<PsiNode<RsPatSlice>>(self.bccx.db)
                .is_some_and(|slice| AnyRsElement::from(slice) == loan_path.element)
    }

    pub fn check_loans(&mut self, body: &PsiNode<RsBlock>) {
        let bccx = self.bccx;
        let mc = MemoryCategorizationContext::new(&bccx.impl_lookup, &*bccx.inference);
        ExprUseWalker::new(self, mc).consume_body(body);
    }

    /// Reports an error if assigning to `loan_path` will use a moved/uninitialized value.
    /// Mainly this is concerned with detecting derefs of uninitialized pointers.
    fn check_if_assigned_path_is_moved(&self, element: &AnyRsElement, loan_path: &LoanPath) {
        if let LoanPathKind::Downcast {
            loan_path: base, ..
        } = &loan_path.kind
        {
            self.check_if_assigned_path_is_moved(element, base);
        }
        // assigning to `x` does not require that `x` is initialized, so process only `Extend`
        let LoanPathKind::Extend {
            loan_path: base_loan_path,
            lp_element,
            ..
        } = &loan_path.kind
        else {
            return;
        };

        let is_field = matches!(
            lp_element,
            LoanPathElement::Interior(interior) if matches!(interior.kind, InteriorKind::Field { .. })
        );
        if is_field {
            if base_loan_path.ty.is_adt_with_destructor(self.bccx.db) {
                self.move_data
                    .each_move_of(element, base_loan_path, |_, _| false);
            } else {
                self.check_if_assigned_path_is_moved(element, base_loan_path);
            }
        } else {
            self.check_if_path_is_moved(element, base_loan_path);
        }
    }

    fn consume_common(&self, element: &AnyRsElement, cmt: &Cmt) {
        let Some(loan_path) = LoanPath::compute_for(cmt) else {
            return;
        };
        self.check_if_path_is_moved(element, &loan_path);
    }
}

impl Delegate for CheckLoanContext<'_, '_> {
    fn consume(&mut self, element: &AnyRsElement, cmt: &Cmt, _mode: ConsumeMode) {
        self.consume_common(element, cmt);
    }

    fn matched_pat(&mut self, _pat: &PsiNode<RsPat>, _cmt: &Cmt, _mode: MatchMode) {}

    fn consume_pat(&mut self, pat: &PsiNode<RsPat>, cmt: &Cmt, _mode: ConsumeMode) {
        if let Some(element) = AnyRsElement::from_psi_node(pat.upcast()) {
            self.consume_common(&element, cmt);
        }
    }

    fn declaration_without_init(&mut self, _binding: &PsiNode<RsPatBinding>) {}

    fn mutate(&mut self, _assignment_element: &AnyRsElement, assignee_cmt: &Cmt, mode: MutateMode) {
        let Some(loan_path) = LoanPath::compute_for(assignee_cmt) else {
            return;
        };
        match mode {
            MutateMode::Init | MutateMode::JustWrite => {
                // In a case like `path = 1`, path does not have to be FULLY initialized, but we still
                // must be careful lest it contains derefs of pointers.
                self.check_if_assigned_path_is_moved(&assignee_cmt.element, &loan_path);
            }
            MutateMode::WriteAndRead => {
                // In a case like `path += 1`, path must be fully initialized, since we will read it before we write it
                self.check_if_path_is_moved(&assignee_cmt.element, &loan_path);
            }
        }
    }

    fn use_element(&mut self, _element: &AnyRsElement, _cmt: &Cmt) {}
}
