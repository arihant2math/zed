//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/borrowck/gatherLoans/GatherLoans.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPat, RsPatBinding};

use crate::dfa::borrowck::gather_loans::gather_moves::GatherMoveContext;
use crate::dfa::borrowck::{BorrowCheckContext, LoanPath, MoveData};
use crate::dfa::{
    Cmt, ConsumeMode, Delegate, ExprUseWalker, MatchMode, MemoryCategorizationContext, MutateMode,
};
use crate::psi::element::PsiNode;
use crate::psi::ext::AnyRsElement;
use crate::types::extensions::ExtensionsRsPatBindingExt;

pub struct GatherLoanContext<'a, 'db> {
    bccx: &'a BorrowCheckContext<'db>,
    gmcx: GatherMoveContext<'a, 'db>,
}

impl<'a, 'db> GatherLoanContext<'a, 'db> {
    pub fn new(db: &'db RoverDb, bccx: &'a BorrowCheckContext<'db>, move_data: MoveData) -> Self {
        Self {
            bccx,
            gmcx: GatherMoveContext::new(db, bccx, move_data),
        }
    }

    /// Guarantees that `cmt` is assignable, or reports an error
    fn guarantee_assignment_valid(
        &mut self,
        assignment: &AnyRsElement,
        cmt: &Cmt,
        mode: MutateMode,
    ) {
        // `loan_path` may be `None` with e.g. `*foo() = 5`
        // In such cases, there is no need to check for conflicts with moves etc, just ignore
        let Some(loan_path) = LoanPath::compute_for(cmt) else {
            return;
        };
        // Some mutability and aliasability checks will be there (not implemented yet)
        self.gmcx
            .gather_assignment(loan_path, assignment, &cmt.element, mode);
    }

    pub fn check(mut self) -> MoveData {
        let bccx = self.bccx;
        let mc = MemoryCategorizationContext::new(&bccx.impl_lookup, &*bccx.inference);
        ExprUseWalker::new(&mut self, mc).consume_body(&bccx.body);
        self.gmcx.into_move_data()
    }
}

impl Delegate for GatherLoanContext<'_, '_> {
    fn consume(&mut self, element: &AnyRsElement, cmt: &Cmt, mode: ConsumeMode) {
        if let ConsumeMode::Move { reason } = mode {
            self.gmcx.gather_move_from_expr(element, cmt, reason);
        }
    }

    fn matched_pat(&mut self, _pat: &PsiNode<RsPat>, _cmt: &Cmt, _mode: MatchMode) {}

    fn consume_pat(&mut self, pat: &PsiNode<RsPat>, cmt: &Cmt, mode: ConsumeMode) {
        if let ConsumeMode::Move { .. } = mode {
            self.gmcx.gather_move_from_pat(pat, cmt);
        }
    }

    fn declaration_without_init(&mut self, binding: &PsiNode<RsPatBinding>) {
        let ty = binding.type_(self.gmcx.db);
        self.gmcx.gather_declaration(binding, ty);
    }

    fn mutate(&mut self, assignment_element: &AnyRsElement, assignee_cmt: &Cmt, mode: MutateMode) {
        self.guarantee_assignment_valid(assignment_element, assignee_cmt, mode);
    }

    fn use_element(&mut self, _element: &AnyRsElement, _cmt: &Cmt) {}
}
