//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/borrowck/gatherLoans/GatherMoves.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPat, RsPatBinding};

use crate::dfa::borrowck::{BorrowCheckContext, LoanPath, MoveData, MoveKind, MovePlace};
use crate::dfa::{Cmt, MoveReason, MutateMode};
use crate::psi::element::PsiNode;
use crate::psi::ext::{AnyRsElement, AnyRsStructOrEnumItemElement};
use crate::types::ty::Ty;

pub struct GatherMoveContext<'a, 'db> {
    pub db: &'db RoverDb,
    bccx: &'a BorrowCheckContext<'db>,
    move_data: MoveData,
}

#[derive(Debug, Clone)]
pub struct GatherMoveInfo {
    pub element: AnyRsElement,
    pub kind: MoveKind,
    pub cmt: Cmt,
    pub move_place: Option<MovePlace>,
}

impl<'a, 'db> GatherMoveContext<'a, 'db> {
    pub fn new(db: &'db RoverDb, bccx: &'a BorrowCheckContext<'db>, move_data: MoveData) -> Self {
        Self { db, bccx, move_data }
    }

    pub fn into_move_data(self) -> MoveData {
        self.move_data
    }

    pub fn gather_declaration(&mut self, binding: &PsiNode<RsPatBinding>, variable_type: Ty) {
        todo!()
    }

    pub fn gather_move_from_expr(&mut self, element: &AnyRsElement, cmt: &Cmt, move_reason: MoveReason) {
        let kind = match move_reason {
            MoveReason::DirectRefMove | MoveReason::PatBindingMove => MoveKind::MoveExpr,
            MoveReason::CaptureMove => MoveKind::Captured,
        };
        let move_info = GatherMoveInfo {
            element: element.clone(),
            kind,
            cmt: cmt.clone(),
            move_place: None,
        };
        self.gather_move(&move_info);
    }

    pub fn gather_move_from_pat(&mut self, move_pat: &PsiNode<RsPat>, cmt: &Cmt) {
        todo!()
    }

    fn gather_move(&mut self, move_info: &GatherMoveInfo) {
        todo!()
    }

    pub fn gather_assignment(
        &mut self,
        loan_path: LoanPath,
        assign: &AnyRsElement,
        assignee: &AnyRsElement,
        mode: MutateMode,
    ) {
        todo!()
    }

    fn get_illegal_move_origin(&self, cmt: &Cmt) -> Option<Cmt> {
        todo!()
    }
}

// TODO: use ImplLookup
pub trait GatherMovesRsStructOrEnumItemElementExt {
    fn has_destructor(&self, db: &RoverDb) -> bool;
}

impl GatherMovesRsStructOrEnumItemElementExt for AnyRsStructOrEnumItemElement {
    fn has_destructor(&self, _db: &RoverDb) -> bool {
        false
    }
}

pub trait GatherMovesTyExt {
    fn is_adt_with_destructor(&self, db: &RoverDb) -> bool;
}

impl GatherMovesTyExt for Ty {
    fn is_adt_with_destructor(&self, db: &RoverDb) -> bool {
        todo!()
    }
}
