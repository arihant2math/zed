//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/common/RsMoveTraitMethodsProcessor.kt

use std::rc::Rc;

use rover_base::stdext::MultiMap;
use rover_core::psi::element::{AnyRsElement, AnyRsMod, PsiNode};
use rover_core::psi::ext::{AnyRsAbstractable, AnyRsMethodOrPath};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_db::edit::{PsiTransaction, PsiTransactionError};
use rover_syntax::generated::nodes::RsTraitItem;
use rustc_hash::FxHashMap;

use super::{ElementToMove, RsMovePathHelper};

/// Adds the trait imports needed to resolve references to trait associated items
/// (`expr.trait_method()`, `Trait::trait_method(expr)`, `Trait::AssocConst`):
/// - outside references, from moved items to methods of traits in scope of `source_mod`;
/// - inside references, from items of `source_mod` to methods of moved traits.
pub struct RsMoveTraitMethodsProcessor<'db> {
    pub db: &'db RoverDb,
    psi_factory: RsPsiFactory,
    source_mod: AnyRsMod,
    target_mod: AnyRsMod,
    path_helper: Rc<RsMovePathHelper<'db>>,
    /// The trait and its use path for each reference that needs a trait import.
    trait_use_paths: FxHashMap<AnyRsMethodOrPath, (PsiNode<RsTraitItem>, String)>,
}

impl<'db> RsMoveTraitMethodsProcessor<'db> {
    pub fn new(
        db: &'db RoverDb,
        psi_factory: RsPsiFactory,
        source_mod: AnyRsMod,
        target_mod: AnyRsMod,
        path_helper: Rc<RsMovePathHelper<'db>>,
    ) -> RsMoveTraitMethodsProcessor<'db> {
        RsMoveTraitMethodsProcessor {
            db,
            psi_factory,
            source_mod,
            target_mod,
            path_helper,
            trait_use_paths: FxHashMap::default(),
        }
    }

    pub fn preprocess_outside_references(
        &mut self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        elements_to_move: &[ElementToMove],
    ) {
        todo!()
    }

    pub fn preprocess_inside_references(
        &mut self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        elements_to_move: &[ElementToMove],
    ) {
        todo!()
    }

    fn preprocess_references_to_trait_assoc_items(
        &mut self,
        references: Vec<AnyRsMethodOrPath>,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        find_trait_use_path: &dyn Fn(&PsiNode<RsTraitItem>) -> Option<String>,
        should_process_trait: &dyn Fn(&PsiNode<RsTraitItem>) -> bool,
    ) {
        todo!()
    }

    pub fn add_trait_imports_for_outside_references(
        &self,
        elements_to_move: &[ElementToMove],
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        todo!()
    }

    pub fn add_trait_imports_for_inside_references(
        &self,
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        todo!()
    }

    fn add_trait_imports_for_references(
        &self,
        references: &[AnyRsMethodOrPath],
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        todo!()
    }
}

fn get_references_to_trait_assoc_items(
    db: &RoverDb,
    elements_to_move: &[ElementToMove],
) -> Vec<AnyRsMethodOrPath> {
    todo!()
}

/// The trait declaring `item`, or the trait implemented by the impl containing it.
fn get_trait(db: &RoverDb, item: &AnyRsAbstractable) -> Option<PsiNode<RsTraitItem>> {
    todo!()
}
