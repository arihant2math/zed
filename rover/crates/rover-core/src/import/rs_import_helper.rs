//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/import/RsImportHelper.kt

use std::slice;

use indexmap::IndexSet;
use rover_db::RoverDb;
use rustc_hash::FxBuildHasher;

use crate::import::{ImportCandidate, ImportCandidatesCollector, ImportContext, Type};
use crate::psi::element::{AnyRsElement, RsElement};
use crate::psi::ext::AnyRsQualifiedNamedElement;
use crate::types::substitution::{EMPTY_SUBSTITUTION, Substitution};
use crate::types::ty::Ty;

/// Imports of items referenced by types and type references.
///
/// Performing an import is a document edit, which belongs to `rover-ide`: functions that import
/// items hand every candidate to import to `importer`, which inserts the `use` item for
/// `context`.
pub struct RsImportHelper;

impl RsImportHelper {
    pub fn import_type_references_from_element(
        db: &RoverDb,
        context: &impl RsElement,
        element: &AnyRsElement,
        importer: &mut dyn FnMut(&ImportCandidate),
    ) {
        RsImportHelper::import_type_references_from_elements(
            db,
            context,
            slice::from_ref(element),
            importer,
        );
    }

    fn import_type_references_from_elements(
        db: &RoverDb,
        context: &impl RsElement,
        elements: &[AnyRsElement],
        importer: &mut dyn FnMut(&ImportCandidate),
    ) {
        let info = RsImportHelper::get_type_references_info_from_elements(db, context, elements);
        RsImportHelper::import_elements(db, context, info.to_import, importer);
    }

    pub fn import_type_references_from_tys(
        db: &RoverDb,
        context: &impl RsElement,
        tys: &[Ty],
        use_aliases: bool,
        skip_unchanged_default_generic_arguments: bool,
        importer: &mut dyn FnMut(&ImportCandidate),
    ) {
        let info = RsImportHelper::get_type_references_info_from_tys(
            db,
            context,
            tys,
            use_aliases,
            skip_unchanged_default_generic_arguments,
        );
        RsImportHelper::import_elements(db, context, info.to_import, importer);
    }

    pub fn import_type_references_from_ty(
        db: &RoverDb,
        context: &impl RsElement,
        ty: &Ty,
        use_aliases: bool,
        skip_unchanged_default_generic_arguments: bool,
        importer: &mut dyn FnMut(&ImportCandidate),
    ) {
        RsImportHelper::import_type_references_from_tys(
            db,
            context,
            slice::from_ref(ty),
            use_aliases,
            skip_unchanged_default_generic_arguments,
            importer,
        );
    }

    pub fn import_element(
        db: &RoverDb,
        context: &impl RsElement,
        element: AnyRsQualifiedNamedElement,
        importer: &mut dyn FnMut(&ImportCandidate),
    ) {
        RsImportHelper::import_elements(db, context, [element], importer);
    }

    /// Does nothing unless importing out-of-scope items is enabled in the code insight settings.
    pub fn import_elements(
        db: &RoverDb,
        context: &impl RsElement,
        elements: impl IntoIterator<Item = AnyRsQualifiedNamedElement>,
        importer: &mut dyn FnMut(&ImportCandidate),
    ) {
        todo!()
    }

    /// The path to `element` from the containing mod of `context`, taking into account
    /// reexports and glob imports.
    pub fn find_path(
        db: &RoverDb,
        context: &impl RsElement,
        element: &AnyRsQualifiedNamedElement,
    ) -> Option<String> {
        let import_context = ImportContext::from_rs_element(db, context, Type::Other, None)?;
        let candidate =
            ImportCandidatesCollector::find_import_candidate(db, &import_context, element)?;
        Some(candidate.info.use_path().to_owned())
    }

    /// Traverses type references in `elements` and collects all items that are unresolved in
    /// `context`.
    fn get_type_references_info_from_elements(
        db: &RoverDb,
        context: &impl RsElement,
        elements: &[AnyRsElement],
    ) -> TypeReferencesInfo {
        RsImportHelper::get_type_references_info(db, context, elements, |element, result| {
            RsImportHelper::collect_import_subjects_from_type_references(db, element, result)
        })
    }

    /// Traverses types in `elem_tys` and collects all items that are unresolved in `context`.
    pub fn get_type_references_info_from_tys(
        db: &RoverDb,
        context: &impl RsElement,
        elem_tys: &[Ty],
        use_aliases: bool,
        skip_unchanged_default_generic_arguments: bool,
    ) -> TypeReferencesInfo {
        RsImportHelper::get_type_references_info(db, context, elem_tys, |ty, result| {
            RsImportHelper::collect_import_subjects_from_ty(
                db,
                ty,
                &EMPTY_SUBSTITUTION,
                result,
                use_aliases,
                skip_unchanged_default_generic_arguments,
            )
        })
    }

    fn get_type_references_info<T>(
        db: &RoverDb,
        context: &impl RsElement,
        elements: &[T],
        mut collector: impl FnMut(&T, &mut IndexSet<AnyRsQualifiedNamedElement, FxBuildHasher>),
    ) -> TypeReferencesInfo {
        let mut result = IndexSet::default();
        for element in elements {
            collector(element, &mut result);
        }
        RsImportHelper::process_raw_import_subjects(db, context, &result)
    }

    fn collect_import_subjects_from_type_references(
        db: &RoverDb,
        context: &AnyRsElement,
        result: &mut IndexSet<AnyRsQualifiedNamedElement, FxBuildHasher>,
    ) {
        todo!()
    }

    fn collect_import_subjects_from_ty(
        db: &RoverDb,
        ty: &Ty,
        subst: &Substitution,
        result: &mut IndexSet<AnyRsQualifiedNamedElement, FxBuildHasher>,
        use_aliases: bool,
        skip_unchanged_default_generic_arguments: bool,
    ) {
        todo!()
    }

    /// Keeps the items of `raw_import_subjects` that are unresolved in `context` and splits them
    /// into the items that should be imported and the items that can't be imported.
    fn process_raw_import_subjects(
        db: &RoverDb,
        context: &impl RsElement,
        raw_import_subjects: &IndexSet<AnyRsQualifiedNamedElement, FxBuildHasher>,
    ) -> TypeReferencesInfo {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TypeReferencesInfo {
    /// Unresolved items that should be imported.
    pub to_import: IndexSet<AnyRsQualifiedNamedElement, FxBuildHasher>,
    /// Unresolved items that can't be imported.
    pub to_qualify: IndexSet<AnyRsQualifiedNamedElement, FxBuildHasher>,
}
