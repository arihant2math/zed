//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/borrowck/gatherLoans/GatherMoves.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPat, RsPatBinding};

use crate::dfa::borrowck::{
    BorrowCheckContext, LoanPath, LoanPathKind, MoveData, MoveKind, MovePlace,
};
use crate::dfa::{Categorization, Cmt, InteriorKind, MoveReason, MutateMode};
use crate::psi::element::{FromPsiNode, PsiNode};
use crate::psi::ext::{AnyRsElement, AnyRsStructOrEnumItemElement};
use crate::types::ty::{Ty, TyKind};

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
        Self {
            db,
            bccx,
            move_data,
        }
    }

    pub fn into_move_data(self) -> MoveData {
        self.move_data
    }

    pub fn gather_declaration(&mut self, binding: &PsiNode<RsPatBinding>, variable_type: Ty) {
        let declaration = AnyRsElement::from(binding.clone());
        let loan_path = LoanPath::new(
            LoanPathKind::Var {
                declaration: declaration.clone(),
            },
            variable_type,
            declaration.clone(),
        );
        self.move_data
            .add_move(self.db, &loan_path, &declaration, MoveKind::Declared);
    }

    pub fn gather_move_from_expr(
        &mut self,
        element: &AnyRsElement,
        cmt: &Cmt,
        move_reason: MoveReason,
    ) {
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
        let pat_move_place = match move_pat.syntax_node(self.db) {
            RsPat::PatIdent(pat_ident) => pat_ident.pat_binding().map(|binding| MovePlace {
                name: PsiNode::new(binding).into(),
            }),
            _ => None,
        };
        let move_info = GatherMoveInfo {
            element: AnyRsElement::from_psi_node(move_pat.upcast())
                .expect("invariant: every Rust PSI element is an AnyRsElement"),
            kind: MoveKind::MovePat,
            cmt: cmt.clone(),
            move_place: pat_move_place,
        };
        self.gather_move(&move_info);
    }

    fn gather_move(&mut self, move_info: &GatherMoveInfo) {
        if let Some(from) = self.get_illegal_move_origin(&move_info.cmt) {
            self.bccx.report_move_error(from);
        } else {
            let Some(loan_path) = LoanPath::compute_for(&move_info.cmt) else {
                return;
            };
            self.move_data
                .add_move(self.db, &loan_path, &move_info.element, move_info.kind);
        }
    }

    pub fn gather_assignment(
        &mut self,
        loan_path: LoanPath,
        assign: &AnyRsElement,
        assignee: &AnyRsElement,
        mode: MutateMode,
    ) {
        self.move_data
            .add_assignment(self.db, &loan_path, assign, assignee, mode);
    }

    fn get_illegal_move_origin(&self, cmt: &Cmt) -> Option<Cmt> {
        match cmt.category.as_ref()? {
            Categorization::Rvalue { .. } | Categorization::Local { .. } => None,
            Categorization::Deref { cmt: base, .. } => {
                if base.ty.is_box(self.db) {
                    None
                } else {
                    Some(cmt.clone())
                }
            }
            Categorization::StaticItem => Some(cmt.clone()),
            Categorization::Interior(interior) => match interior.kind {
                InteriorKind::Field { .. } | InteriorKind::Pattern(_) => {
                    self.illegal_move_origin_via_base(cmt, &interior.cmt)
                }
                InteriorKind::Index => Some(cmt.clone()),
            },
            Categorization::Downcast { cmt: base, .. } => {
                self.illegal_move_origin_via_base(cmt, base)
            }
        }
    }

    fn illegal_move_origin_via_base(&self, cmt: &Cmt, base: &Cmt) -> Option<Cmt> {
        match base.ty.kind() {
            TyKind::Adt(adt) => {
                if adt.item.has_destructor(self.db) {
                    Some(cmt.clone())
                } else {
                    self.get_illegal_move_origin(base)
                }
            }
            TyKind::Slice(_) => Some(cmt.clone()),
            _ => self.get_illegal_move_origin(base),
        }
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
        matches!(self.kind(), TyKind::Adt(adt) if adt.item.has_destructor(db))
    }
}
