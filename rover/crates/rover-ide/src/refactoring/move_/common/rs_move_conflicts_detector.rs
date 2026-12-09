//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/common/RsMoveConflictsDetector.kt

use rover_base::stdext::MultiMap;
use rover_base::user_data::Key;
use rover_core::psi::element::{AnyRsElement, AnyRsMod, PsiNode};
use rover_core::psi::ext::AnyRsStructOrEnumItemElement;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsImplItem;
use rustc_hash::FxHashSet;

use super::{ElementToMove, RsMoveReferenceInfo};

/// Collects the conflicts of a move: references that become inaccessible and impls that become
/// incoherent.
pub struct RsMoveConflictsDetector<'db> {
    pub db: &'db RoverDb,
    elements_to_move: Vec<ElementToMove>,
    source_mod: AnyRsMod,
    target_mod: AnyRsMod,
    pub items_to_make_public: FxHashSet<AnyRsElement>,
}

impl<'db> RsMoveConflictsDetector<'db> {
    pub const RS_ELEMENT_FOR_CHECK_INSIDE_REFERENCES_VISIBILITY: Key<AnyRsElement> =
        Key::new("RS_ELEMENT_FOR_CHECK_INSIDE_REFERENCES_VISIBILITY");

    pub fn new(
        db: &'db RoverDb,
        elements_to_move: Vec<ElementToMove>,
        source_mod: AnyRsMod,
        target_mod: AnyRsMod,
    ) -> RsMoveConflictsDetector<'db> {
        RsMoveConflictsDetector {
            db,
            elements_to_move,
            source_mod,
            target_mod,
            items_to_make_public: FxHashSet::default(),
        }
    }

    pub fn detect_inside_references_visibility_problems(
        &mut self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        inside_references: &[RsMoveReferenceInfo],
    ) {
        todo!()
    }

    fn update_items_to_make_public(&mut self, inside_references: &[RsMoveReferenceInfo]) {
        todo!()
    }

    pub fn detect_outside_references_visibility_problems(
        &self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        outside_references: &[RsMoveReferenceInfo],
    ) {
        todo!()
    }

    fn detect_references_visibility_problems(
        &self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        references: &[RsMoveReferenceInfo],
    ) {
        todo!()
    }

    /// Checks only the references from `source_mod`: finding all references would be very slow
    /// when moving e.g. many files.
    fn detect_private_field_or_method_inside_references(
        &self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
    ) {
        todo!()
    }

    /// Checks the visibility of `target` (an `RsVisible` among the moved items) from
    /// `reference_element` by copying the moved item containing `target` into a temporary child
    /// module of `target_mod`.
    fn check_visibility_for_inside_reference(
        &self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        reference_element: &AnyRsElement,
        target: &AnyRsElement,
    ) {
        todo!()
    }

    fn detect_private_field_or_method_outside_references(
        &self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
    ) {
        todo!()
    }

    /// Checks references to fields and methods (field lookups, method calls, struct literal
    /// fields, field patterns, tuple struct patterns and non-simple paths such as UFCS paths) in
    /// `elements_to_check` with `check_visibility(conflicts, reference, target)`.
    fn detect_private_field_or_method_references(
        &self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        elements_to_check: impl Iterator<Item = AnyRsElement>,
        check_visibility: &dyn Fn(
            &mut MultiMap<AnyRsElement, String>,
            &AnyRsElement,
            &AnyRsElement,
        ),
    ) {
        todo!()
    }

    /// Checks impls when moving to another crate.
    ///
    /// Inherent impls must be defined in the same crate as the type (E0116): a moved inherent
    /// impl must be moved together with its type, and a moved struct or enum must be moved
    /// together with all its inherent impls. Impls for trait objects are not checked.
    ///
    /// Trait impls must satisfy the orphan rules (E0117): for a moved trait impl
    /// `impl<P1..=Pn> Trait<T1..=Tn> for T0`, either the trait is in the target crate or one of
    /// `T0..=Tn` is local. Uncovering is not checked.
    pub fn check_impls(&self, conflicts: &mut MultiMap<AnyRsElement, String>) {
        todo!()
    }

    fn check_trait_impl_is_coherent_after_move(
        &self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        impl_: &PsiNode<RsImplItem>,
    ) {
        todo!()
    }

    fn check_struct_is_moved_together_with_inherent_impl(
        &self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        structs_to_move: &FxHashSet<AnyRsStructOrEnumItemElement>,
        inherent_impls_to_move: &FxHashSet<PsiNode<RsImplItem>>,
    ) {
        todo!()
    }

    /// Only finds inherent impls in the files of the moved structs, where they usually are.
    fn check_inherent_impl_is_moved_together_with_struct(
        &self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        structs_to_move: &FxHashSet<AnyRsStructOrEnumItemElement>,
        inherent_impls_to_move: &FxHashSet<PsiNode<RsImplItem>>,
    ) {
        todo!()
    }
}

/// Reports that `reference` uses `target`, which will be inaccessible after the move.
pub fn add_visibility_conflict(
    db: &RoverDb,
    conflicts: &mut MultiMap<AnyRsElement, String>,
    reference: &AnyRsElement,
    target: &AnyRsElement,
) {
    todo!()
}
