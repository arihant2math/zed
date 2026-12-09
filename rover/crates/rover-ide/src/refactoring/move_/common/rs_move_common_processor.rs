//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/common/RsMoveCommonProcessor.kt

use std::hash::Hash;
use std::rc::Rc;

use rover_base::stdext::MultiMap;
use rover_core::psi::element::{AnyRsElement, AnyRsItemElement, AnyRsMod, FromPsiNode, PsiNode};
use rover_core::psi::ext::AnyRsQualifiedNamedElement;
use rover_core::psi::rs_code_fragment_factory::RsCodeFragmentFactory;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_db::edit::{PsiTransaction, PsiTransactionError};
use rover_syntax::generated::nodes::RsPath;
use rustc_hash::FxHashMap;

use super::{
    RsMoveConflictsDetector, RsMovePathHelper, RsMoveReferenceInfo, RsMoveTraitMethodsProcessor,
    RsMoveUsageInfo, RsMoveUtil,
};

/// An element moved by the move refactoring: a top level item, or a module (an inline module
/// or a file).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ElementToMove {
    ItemToMove(AnyRsItemElement),
    ModToMove(AnyRsMod),
}

impl ElementToMove {
    pub fn element(&self) -> AnyRsElement {
        match self {
            ElementToMove::ItemToMove(item) => item.clone().into(),
            ElementToMove::ModToMove(mod_) => mod_.clone().into(),
        }
    }

    pub fn from_item(item: AnyRsItemElement) -> ElementToMove {
        match item {
            AnyRsItemElement::ModItem(mod_) => ElementToMove::ModToMove(AnyRsMod::ModItem(mod_)),
            item => ElementToMove::ItemToMove(item),
        }
    }
}

/// Why a move can't be performed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum RsMoveError {
    #[error("No items to move")]
    NoItemsToMove,
    #[error("Elements to move must belong to single parent mod")]
    MultipleSourceMods,
    #[error("Source and destination modules should be different")]
    SameSourceAndTargetMod,
}

/// The part of the move refactoring shared by moving files and moving top level items.
///
/// 1. Check conflicts (the target module already has an item with the same name).
/// 2. Check visibility conflicts: the targets of all references (paths, struct/enum fields in
///    literals and patterns, method calls) from moved items (to the old module and to other
///    modules) and to moved items (from the old module and from other modules) must remain
///    accessible after the move.
/// 3. Update the `pub(in path)` visibility restrictions of moved items.
/// 4. Move the items, making them public if necessary.
/// 5. Update outside references (from moved items): replace relative paths (`super::`), add
///    necessary imports (including trait imports for trait methods), and replace paths that
///    don't resolve any more (e.g. absolute paths that now need to go through reexports).
/// 6. Update inside references (to moved items): change existing imports (removing those in the
///    new module) and fix unresolved paths (including trait methods).
///
/// Each reference is described by an [`RsMoveReferenceInfo`], which gives the new path to
/// replace its old path with. [`RsMoveCommonProcessor::find_usages`] finds the usages,
/// [`RsMoveCommonProcessor::preprocess_usages`] creates reference infos for them and checks
/// visibility conflicts, and [`RsMoveCommonProcessor::perform_refactoring`] moves the elements
/// and updates the references with [`super::RsMoveRetargetReferencesProcessor`].
pub struct RsMoveCommonProcessor<'db> {
    pub db: &'db RoverDb,
    elements_to_move: Vec<ElementToMove>,
    target_mod: AnyRsMod,
    psi_factory: RsPsiFactory,
    code_fragment_factory: RsCodeFragmentFactory<'db>,
    source_mod: AnyRsMod,
    path_helper: Rc<RsMovePathHelper<'db>>,
    conflicts_detector: Option<RsMoveConflictsDetector<'db>>,
    trait_methods_processor: RsMoveTraitMethodsProcessor<'db>,
    outside_references: Vec<RsMoveReferenceInfo>,
    /// The old paths of outside references and self references (`RsPath`s, or `RsPatIdent`s for
    /// nullary enum variants in bindings) inside the moved elements, recorded before the move
    /// so that their copies in `target_mod` can be found afterwards.
    paths_old_before_move: Vec<AnyRsElement>,
    /// The targets of inside references that are descendants of the moved elements (in the
    /// file of `source_mod`), recorded before the move so that their copies in `target_mod`
    /// can be found afterwards.
    targets_before_move: Vec<AnyRsQualifiedNamedElement>,
}

impl<'db> RsMoveCommonProcessor<'db> {
    pub fn new(
        db: &'db RoverDb,
        elements_to_move: Vec<ElementToMove>,
        target_mod: AnyRsMod,
    ) -> Result<RsMoveCommonProcessor<'db>, RsMoveError> {
        if elements_to_move.is_empty() {
            return Err(RsMoveError::NoItemsToMove);
        }
        let mut source_mods = Vec::new();
        for element in &elements_to_move {
            let source_mod = RsMoveUtil::containing_mod_strict(db, &element.element());
            if !source_mods.contains(&source_mod) {
                source_mods.push(source_mod);
            }
        }
        let Ok([Some(source_mod)]) = <[_; 1]>::try_from(source_mods) else {
            return Err(RsMoveError::MultipleSourceMods);
        };
        if target_mod == source_mod {
            return Err(RsMoveError::SameSourceAndTargetMod);
        }

        let psi_factory = RsPsiFactory::new();
        let path_helper = Rc::new(RsMovePathHelper::new(db, target_mod.clone()));
        let trait_methods_processor = RsMoveTraitMethodsProcessor::new(
            db,
            psi_factory,
            source_mod.clone(),
            target_mod.clone(),
            Rc::clone(&path_helper),
        );
        Ok(RsMoveCommonProcessor {
            db,
            elements_to_move,
            target_mod,
            psi_factory,
            code_fragment_factory: RsCodeFragmentFactory::new(db),
            source_mod,
            path_helper,
            conflicts_detector: None,
            trait_methods_processor,
            outside_references: Vec::new(),
            paths_old_before_move: Vec::new(),
            targets_before_move: Vec::new(),
        })
    }

    /// Finds the references to the moved elements, sorted by containing module and offset.
    ///
    /// Direct references refer to one of the moved elements. Indirect references refer to
    /// items inside moved modules through imports that remain in the source module
    /// (`use inner::func;` when moving `mod inner`).
    pub fn find_usages(&self) -> Vec<RsMoveUsageInfo> {
        todo!()
    }

    fn find_direct_inside_references(&self) -> Vec<Box<dyn RsReference>> {
        todo!()
    }

    fn find_indirect_inside_references(&self) -> Vec<Box<dyn RsReference>> {
        todo!()
    }

    fn create_move_usage_info(&self, reference: Box<dyn RsReference>) -> Option<RsMoveUsageInfo> {
        todo!()
    }

    /// Creates the reference infos of all references and checks visibility conflicts. Returns
    /// `false` if the operation was cancelled.
    pub fn preprocess_usages(
        &mut self,
        usages: &mut [RsMoveUsageInfo],
        conflicts: &mut MultiMap<AnyRsElement, String>,
    ) -> bool {
        todo!()
    }

    /// Collects the references from the moved elements that have to be updated: absolute
    /// references (starting with `::`, `crate` or a crate name) to the source or the target
    /// crate, references starting with `super`, and references from the scope of the old module
    /// to its items or to items imported in it.
    fn collect_outside_references(&mut self) -> Vec<RsMoveReferenceInfo> {
        todo!()
    }

    /// Paths to macros are only handled when the macro is in another crate.
    fn check_macro_call_path(&self, path: &PsiNode<RsPath>) -> bool {
        todo!()
    }

    fn create_outside_reference_info(
        &self,
        path_original: &AnyRsElement,
        target: &AnyRsQualifiedNamedElement,
    ) -> Option<RsMoveReferenceInfo> {
        todo!()
    }

    /// Also processes self references.
    fn preprocess_inside_references(
        &mut self,
        usages: &mut [RsMoveUsageInfo],
    ) -> Vec<RsMoveReferenceInfo> {
        todo!()
    }

    fn create_inside_reference_info(
        &self,
        path_original: &PsiNode<RsPath>,
        target: &AnyRsQualifiedNamedElement,
    ) -> Option<RsMoveReferenceInfo> {
        todo!()
    }

    /// Converts a reference to a moved module into a reference to the item it is a prefix of
    /// (`mod1::mod2` in `mod1::mod2::mod3::Struct::<T>::func::<R>()` gives
    /// `mod1::mod2::mod3::Struct`), so that references to items are processed rather than
    /// references to modules.
    fn convert_to_full_reference(
        &self,
        reference: &RsMoveReferenceInfo,
    ) -> Option<RsMoveReferenceInfo> {
        todo!()
    }

    /// Moves the elements with `move_elements`, which returns the moved elements, and updates
    /// all references.
    pub fn perform_refactoring(
        &mut self,
        usages: &mut [RsMoveUsageInfo],
        transaction: &mut PsiTransaction,
        move_elements: impl FnOnce(
            &RsMoveCommonProcessor<'db>,
            &mut PsiTransaction,
        ) -> Result<Vec<ElementToMove>, PsiTransactionError>,
    ) -> Result<(), PsiTransactionError> {
        todo!()
    }

    fn update_outside_references_in_vis_restrictions(
        &self,
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        todo!()
    }

    /// Points the outside references at the copies of their old paths in the moved elements.
    fn restore_outside_reference_infos_after_move(
        &mut self,
        path_mapping: &FxHashMap<AnyRsElement, AnyRsElement>,
    ) {
        todo!()
    }

    /// Points the inside references at the copies of their targets in the moved elements, and
    /// self references at the copies of their old paths.
    fn update_inside_reference_infos_if_needed(
        &self,
        references: &mut [RsMoveReferenceInfo],
        path_mapping: &FxHashMap<AnyRsElement, AnyRsElement>,
    ) {
        todo!()
    }

    /// Maps the elements of `elements_before_move` to their copies among the descendants of the
    /// moved elements.
    fn create_mapping<T: FromPsiNode + Clone + Eq + Hash>(
        &self,
        elements_before_move: &[T],
    ) -> FxHashMap<T, T> {
        todo!()
    }

    fn restore_path_old_after_move(
        &self,
        reference: &mut RsMoveReferenceInfo,
        path_mapping: &FxHashMap<AnyRsElement, AnyRsElement>,
    ) {
        todo!()
    }

    /// Makes `item` public if references to it would become inaccessible, and updates its
    /// `pub(in path)` visibility restriction.
    pub fn update_moved_item_visibility(
        &self,
        item: &AnyRsItemElement,
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        todo!()
    }
}
