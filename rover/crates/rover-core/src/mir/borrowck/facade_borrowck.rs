//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/borrowck/FacadeBorrowck.kt

use std::sync::Arc;

use rover_db::{Relocate, RoverDb, TreeRelocation};

use crate::mir::borrowck::{MirBorrowCheckVisitor, borrows_out_of_scope_at_location};
use crate::mir::dataflow::framework::{
    Analysis, BorrowCheckResults, BorrowSet, UtilsMirBodyExt, visit_results,
};
use crate::mir::dataflow::impls::{Borrows, MaybeUninitializedPlaces};
use crate::mir::dataflow::move_::MoveData;
use crate::mir::schemas::MirBody;
use crate::mir::schemas::impls::MirBodyImpl;
use crate::psi::element::{AnyRsElement, AnyRsItemElement, PsiElement};

#[allow(clippy::mutable_key_type)]
pub fn do_mir_borrow_check(db: &RoverDb, body: &MirBodyImpl) -> MirBorrowCheckResult {
    let move_data = Arc::new(MoveData::gather_moves(db, body));
    let locals_are_invalidated_at_exit = matches!(
        body.source_element()
            .ancestor_or_self::<AnyRsItemElement>(db),
        Some(AnyRsItemElement::Function(_))
    );
    let borrow_set = Arc::new(BorrowSet::build(
        body,
        locals_are_invalidated_at_exit,
        &move_data,
    ));

    let borrows_out_of_scope = borrows_out_of_scope_at_location(body, &borrow_set);
    let borrows = Borrows::new(borrow_set.clone(), borrows_out_of_scope);
    let borrows = borrows.into_engine(body).iterate_to_fix_point();
    let maybe_uninitialized_places = MaybeUninitializedPlaces::new(db, move_data.clone());
    let uninitialized_places = maybe_uninitialized_places
        .into_engine(body)
        .iterate_to_fix_point();

    let mut visitor = MirBorrowCheckVisitor::new(
        body,
        &move_data,
        &borrow_set,
        locals_are_invalidated_at_exit,
    );
    let results = BorrowCheckResults::new(uninitialized_places, borrows);
    visit_results(
        &results,
        &body.get_basic_blocks_in_post_order(),
        &mut visitor,
    );
    visitor.result()
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MirBorrowCheckResult {
    pub uses_of_uninitialized_variable: Vec<AnyRsElement>,
    pub uses_of_moved_value: Vec<AnyRsElement>,
    pub move_out_while_borrowed_values: Vec<AnyRsElement>,
}

impl Relocate for MirBorrowCheckResult {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<MirBorrowCheckResult> {
        Some(MirBorrowCheckResult {
            uses_of_uninitialized_variable: self
                .uses_of_uninitialized_variable
                .relocate(relocation)?,
            uses_of_moved_value: self.uses_of_moved_value.relocate(relocation)?,
            move_out_while_borrowed_values: self
                .move_out_while_borrowed_values
                .relocate(relocation)?,
        })
    }
}
