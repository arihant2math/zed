//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/borrowck/BorrowChecker.kt

use std::cell::RefCell;
use std::sync::Arc;

use indexmap::IndexSet;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsBlock;
use rustc_hash::FxBuildHasher;

use crate::dfa::borrowck::{FlowedMoveData, LoanPath, Move};
use crate::dfa::{Cmt, ControlFlowGraph};
use crate::psi::element::{AnyRsElement, AnyRsInferenceContextOwner, PsiNode};
use crate::resolve::ImplLookup;
use crate::types::infer::RsInferenceResult;

pub struct BorrowCheckContext<'db> {
    pub db: &'db RoverDb,
    pub inference: Arc<RsInferenceResult>,
    pub body: PsiNode<RsBlock>,
    pub cfg: Arc<ControlFlowGraph>,
    pub impl_lookup: ImplLookup<'db>,
    uses_of_moved_value: RefCell<IndexSet<UseOfMovedValueError, FxBuildHasher>>,
    uses_of_uninitialized_variable: RefCell<IndexSet<UseOfUninitializedVariable, FxBuildHasher>>,
    move_errors: RefCell<Vec<MoveError>>,
}

impl<'db> BorrowCheckContext<'db> {
    fn new(
        db: &'db RoverDb,
        inference: Arc<RsInferenceResult>,
        body: PsiNode<RsBlock>,
        cfg: Arc<ControlFlowGraph>,
    ) -> BorrowCheckContext<'db> {
        todo!()
    }

    pub fn build_for(
        db: &'db RoverDb,
        owner: &AnyRsInferenceContextOwner,
    ) -> Option<BorrowCheckContext<'db>> {
        todo!()
    }

    pub fn check(&self) -> BorrowCheckResult {
        todo!()
    }

    fn build_analysis_data(&self) -> Option<AnalysisData> {
        todo!()
    }

    pub fn report_use_of_moved_value(&self, loan_path: &LoanPath, move_: &Move) {
        todo!()
    }

    pub fn report_move_error(&self, from: Cmt) {
        self.move_errors.borrow_mut().push(MoveError { from });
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

#[derive(Debug, Clone)]
pub struct MoveError {
    pub from: Cmt,
}
