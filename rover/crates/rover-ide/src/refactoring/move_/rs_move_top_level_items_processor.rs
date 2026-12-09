//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/RsMoveTopLevelItemsProcessor.kt

use indexmap::IndexSet;
use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsItemElement, AnyRsMod};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::framework::refactoring::{RefactoringConflict, RefactoringContext};
use crate::refactoring::move_::common::{
    ElementToMove, RsMoveCommonProcessor, RsMoveError, RsMoveUsageInfo,
};

/// See overview of move refactoring in comment for [`RsMoveCommonProcessor`].
pub struct RsMoveTopLevelItemsProcessor<'db> {
    items_to_move: IndexSet<AnyRsItemElement>,
    target_mod: AnyRsMod,
    search_for_references: bool,
    common_processor: RsMoveCommonProcessor<'db>,
}

impl<'db> RsMoveTopLevelItemsProcessor<'db> {
    pub fn new(
        db: &'db RoverDb,
        items_to_move: IndexSet<AnyRsItemElement>,
        target_mod: AnyRsMod,
        search_for_references: bool,
    ) -> Result<RsMoveTopLevelItemsProcessor<'db>, RsMoveError> {
        let elements_to_move = items_to_move
            .iter()
            .map(|item| ElementToMove::from_item(item.clone()))
            .collect();
        let common_processor =
            RsMoveCommonProcessor::new(db, elements_to_move, target_mod.clone())?;
        Ok(RsMoveTopLevelItemsProcessor {
            items_to_move,
            target_mod,
            search_for_references,
            common_processor,
        })
    }

    pub fn find_usages(&self, db: &RoverDb) -> Vec<RsMoveUsageInfo> {
        if !self.search_for_references {
            return Vec::new();
        }
        self.common_processor.find_usages()
    }

    fn check_no_items_with_same_name(
        &self,
        db: &RoverDb,
        conflicts: &mut Vec<RefactoringConflict>,
    ) {
        todo!()
    }

    /// Returns whether the refactoring should proceed.
    pub fn preprocess_usages(
        &mut self,
        ctx: &mut RefactoringContext<'_>,
        usages: &[RsMoveUsageInfo],
    ) -> bool {
        todo!()
    }

    pub fn perform_refactoring(
        &mut self,
        ctx: &mut RefactoringContext<'_>,
        usages: &[RsMoveUsageInfo],
    ) {
        todo!()
    }

    /// Finds the usages of the items and performs the refactoring without a preview.
    pub fn run(&mut self, ctx: &mut RefactoringContext<'_>) {
        let usages = self.find_usages(ctx.db);
        if self.preprocess_usages(ctx, &usages) {
            self.perform_refactoring(ctx, &usages);
        }
    }

    fn move_items(
        items_to_move: &IndexSet<AnyRsItemElement>,
        target_mod: &AnyRsMod,
        common_processor: &mut RsMoveCommonProcessor<'db>,
        ctx: &mut RefactoringContext<'_>,
    ) -> Vec<ElementToMove> {
        todo!()
    }

    fn move_item(
        item: &AnyRsItemElement,
        target_mod: &AnyRsMod,
        common_processor: &mut RsMoveCommonProcessor<'db>,
        ctx: &mut RefactoringContext<'_>,
        psi_factory: &RsPsiFactory,
    ) -> ElementToMove {
        todo!()
    }

    pub fn command_name(&self) -> String {
        RsBundle::message("command.name.move.items", &[])
    }
}

/// The last element inside the braces of an inline module, the last child of a file.
fn last_child_inner(db: &RoverDb, module: &AnyRsMod) -> Option<SyntaxElement> {
    todo!()
}
