//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/borrowck/FacadeBorrowck.kt

use crate::mir::schemas::impls::MirBodyImpl;
use rover_db::RoverDb;

use crate::psi::element::AnyRsElement;

pub fn do_mir_borrow_check(db: &RoverDb, body: &MirBodyImpl) -> MirBorrowCheckResult {
    todo!()
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MirBorrowCheckResult {
    pub uses_of_uninitialized_variable: Vec<AnyRsElement>,
    pub uses_of_moved_value: Vec<AnyRsElement>,
    pub move_out_while_borrowed_values: Vec<AnyRsElement>,
}
