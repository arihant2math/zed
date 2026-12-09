//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/borrowck/BorrowChecker.kt

use std::cell::RefCell;
use std::sync::Arc;

use indexmap::IndexSet;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsBlock;
use rustc_hash::FxBuildHasher;

use crate::dfa::borrowck::gather_loans::GatherLoanContext;
use crate::dfa::borrowck::{CheckLoanContext, FlowedMoveData, LoanPath, Move, MoveData, MoveKind};
use crate::dfa::{Cmt, ControlFlowGraph};
use crate::psi::element::{AnyRsElement, AnyRsInferenceContextOwner, PsiNode};
use crate::psi::ext::RsInferenceContextOwnerExt;
use crate::resolve::ImplLookup;
use crate::types::extensions::ExtensionsRsInferenceContextOwnerExt;
use crate::types::infer::RsInferenceResult;

pub struct BorrowCheckContext<'db> {
    pub db: &'db RoverDb,
    pub inference: Arc<RsInferenceResult>,
    pub body: PsiNode<RsBlock>,
    pub cfg: Arc<ControlFlowGraph>,
    pub impl_lookup: ImplLookup<'db>,
    uses_of_moved_value: RefCell<IndexSet<UseOfMovedValueError, FxBuildHasher>>,
    uses_of_uninitialized_variable: RefCell<IndexSet<UseOfUninitializedVariable, FxBuildHasher>>,
    move_errors: RefCell<IndexSet<MoveError, FxBuildHasher>>,
}

impl<'db> BorrowCheckContext<'db> {
    fn new(
        db: &'db RoverDb,
        inference: Arc<RsInferenceResult>,
        body: PsiNode<RsBlock>,
        cfg: Arc<ControlFlowGraph>,
    ) -> BorrowCheckContext<'db> {
        let impl_lookup = ImplLookup::relative_to(db, &body);
        BorrowCheckContext {
            db,
            inference,
            body,
            cfg,
            impl_lookup,
            uses_of_moved_value: RefCell::default(),
            uses_of_uninitialized_variable: RefCell::default(),
            move_errors: RefCell::default(),
        }
    }

    pub fn build_for(
        db: &'db RoverDb,
        owner: &AnyRsInferenceContextOwner,
    ) -> Option<BorrowCheckContext<'db>> {
        // TODO: handle body represented by RsExpr
        let AnyRsElement::Block(body) = owner.body(db)? else {
            return None;
        };
        let cfg = owner.control_flow_graph(db)?;
        Some(BorrowCheckContext::new(
            db,
            owner.self_inference_result(db),
            body,
            cfg,
        ))
    }

    pub fn check(&self) -> BorrowCheckResult {
        if let Some(data) = self.build_analysis_data() {
            let mut clcx = CheckLoanContext::new(self, data.move_data);
            clcx.check_loans(&self.body);
        }

        BorrowCheckResult {
            uses_of_moved_value: self.uses_of_moved_value.borrow().iter().cloned().collect(),
            uses_of_uninitialized_variable: self
                .uses_of_uninitialized_variable
                .borrow()
                .iter()
                .cloned()
                .collect(),
            move_errors: self.move_errors.borrow().iter().cloned().collect(),
        }
    }

    fn build_analysis_data(&self) -> Option<AnalysisData> {
        let glcx = GatherLoanContext::new(self.db, self, MoveData::new());
        let move_data = glcx.check();
        if move_data.is_empty() {
            return None;
        }
        let flowed_moves = FlowedMoveData::build_for(move_data, self, &self.cfg);
        Some(AnalysisData {
            move_data: flowed_moves,
        })
    }

    pub fn report_use_of_moved_value(&self, loan_path: &LoanPath, move_: &Move) {
        if move_.kind == MoveKind::Declared {
            self.uses_of_uninitialized_variable
                .borrow_mut()
                .insert(UseOfUninitializedVariable {
                    use_: loan_path.element.clone(),
                });
        } else {
            self.uses_of_moved_value
                .borrow_mut()
                .insert(UseOfMovedValueError {
                    use_: loan_path.element.clone(),
                    move_: move_.clone(),
                });
        }
    }

    pub fn report_move_error(&self, from: Cmt) {
        self.move_errors.borrow_mut().insert(MoveError { from });
    }
}

pub struct AnalysisData {
    pub move_data: FlowedMoveData,
}

#[derive(Debug, Clone)]
pub struct BorrowCheckResult {
    pub uses_of_moved_value: Vec<UseOfMovedValueError>,
    pub uses_of_uninitialized_variable: Vec<UseOfUninitializedVariable>,
    pub move_errors: Vec<MoveError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UseOfMovedValueError {
    pub use_: AnyRsElement,
    pub move_: Move,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UseOfUninitializedVariable {
    pub use_: AnyRsElement,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MoveError {
    pub from: Cmt,
}
