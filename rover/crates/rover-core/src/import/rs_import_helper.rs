//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/import/RsImportHelper.kt

use std::slice;

use indexmap::{IndexMap, IndexSet};
use parking_lot::RwLock;
use rover_base::settings::RsCodeInsightSettings;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPath;
use rustc_hash::{FxBuildHasher, FxHashMap};
use smol_str::SmolStr;

use crate::import::{ImportCandidate, ImportCandidatesCollector, ImportContext, Type};
use crate::psi::element::{
    AnyRsElement, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsElement,
};
use crate::psi::ext::{
    AnyRsQualifiedNamedElement, RsGenericDeclarationExt, RsNamedElement, RsReferenceElement,
};
use crate::resolve::name_resolution::{
    process_nested_scopes_upwards, process_with_shadowing_and_update_scope,
};
use crate::resolve::namespace::{NamespaceRsNamedElementExt, TYPES_N_VALUES};
use crate::resolve::processors::create_stoppable_processor;
use crate::resolve::scope_entry::{Namespaces, ScopeEntry};
use crate::types::extensions::ExtensionsRsTypeReferenceExt;
use crate::types::infer::fold::FoldExt;
use crate::types::substitution::{EMPTY_SUBSTITUTION, Substitution};
use crate::types::ty::Ty;
use crate::types::ty::ty::{
    AnyRsStructOrEnumItemElement, TyAdt, TyKind, TypeVisitable, TypeVisitor,
};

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
        if !RsImportHelper::import_out_of_scope_items(db) {
            return;
        }
        let Some(import_context) = ImportContext::from_rs_element(db, context, Type::Other, None)
        else {
            return;
        };
        for element in elements {
            if let Some(candidate) =
                ImportCandidatesCollector::find_import_candidate(db, &import_context, &element)
            {
                importer(&candidate);
            }
        }
    }

    fn import_out_of_scope_items(db: &RoverDb) -> bool {
        match db.try_service::<RwLock<RsCodeInsightSettings>>() {
            Some(settings) => settings.read().import_out_of_scope_items,
            None => RsCodeInsightSettings::default().import_out_of_scope_items,
        }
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
        let mut paths = Vec::new();
        paths.extend(context.cast::<PsiNode<RsPath>>());
        paths.extend(context.descendants_of_type::<PsiNode<RsPath>>(db));
        for path in paths {
            if path.path(db).is_some() {
                continue;
            }
            let item = path
                .reference(db)
                .and_then(|reference| reference.resolve(db))
                .and_then(|element| element.cast::<AnyRsQualifiedNamedElement>());
            result.extend(item);
        }
    }

    fn collect_import_subjects_from_ty(
        db: &RoverDb,
        ty: &Ty,
        subst: &Substitution,
        result: &mut IndexSet<AnyRsQualifiedNamedElement, FxBuildHasher>,
        use_aliases: bool,
        skip_unchanged_default_generic_arguments: bool,
    ) {
        let mut visitor = ImportSubjectsVisitor {
            db,
            result,
            use_aliases,
            skip_unchanged_default_generic_arguments,
        };
        ty.substitute(subst).visit_with(&mut visitor);
    }

    /// Keeps the items of `raw_import_subjects` that are unresolved in `context` and splits them
    /// into the items that should be imported and the items that can't be imported.
    fn process_raw_import_subjects(
        db: &RoverDb,
        context: &impl RsElement,
        raw_import_subjects: &IndexSet<AnyRsQualifiedNamedElement, FxBuildHasher>,
    ) -> TypeReferencesInfo {
        let mut subjects_with_name: IndexMap<
            AnyRsQualifiedNamedElement,
            Option<SmolStr>,
            FxBuildHasher,
        > = raw_import_subjects
            .iter()
            .map(|subject| (subject.clone(), subject.name(db)))
            .collect();

        let mut items_in_scope = FxHashMap::<SmolStr, Namespaces>::default();
        {
            let mut processor = create_stoppable_processor(|entry| {
                if let Some(element) = entry.element().cast::<AnyRsQualifiedNamedElement>() {
                    let same_name = subjects_with_name
                        .get(&element)
                        .is_some_and(|name| name.as_deref() == Some(entry.name()));
                    if same_name {
                        subjects_with_name.shift_remove(&element);
                    }
                }
                subjects_with_name.is_empty()
            });
            process_with_shadowing_and_update_scope(
                &mut items_in_scope,
                TYPES_N_VALUES,
                &mut processor,
                |it| process_nested_scopes_upwards(db, context, TYPES_N_VALUES, it),
            );
        }

        let mut to_import = IndexSet::default();
        let mut to_qualify = IndexSet::default();
        for (item, name) in subjects_with_name {
            let Some(name) = name else { continue };
            let namespaces = AnyRsNamedElement::from_psi_node(item.psi())
                .map(|named| named.namespaces(db))
                .unwrap_or_default();
            match items_in_scope.get(&name) {
                Some(existing) if existing.intersects(namespaces) => to_qualify.insert(item),
                _ => to_import.insert(item),
            };
        }
        TypeReferencesInfo {
            to_import,
            to_qualify,
        }
    }
}

struct ImportSubjectsVisitor<'a> {
    db: &'a RoverDb,
    result: &'a mut IndexSet<AnyRsQualifiedNamedElement, FxBuildHasher>,
    use_aliases: bool,
    skip_unchanged_default_generic_arguments: bool,
}

impl ImportSubjectsVisitor<'_> {
    fn adt_without_unchanged_defaults(&self, ty: &Ty, adt: &TyAdt) -> Ty {
        let db = self.db;
        let parameters = match &adt.item {
            AnyRsStructOrEnumItemElement::StructItem(item) => item.type_parameters(db),
            AnyRsStructOrEnumItemElement::EnumItem(item) => item.type_parameters(db),
        };
        let mut arguments: Vec<_> = adt.type_arguments.iter().zip(parameters).collect();
        while let Some((argument, parameter)) = arguments.last() {
            let default = parameter
                .type_reference(db)
                .map(|type_reference| type_reference.norm_type(db));
            if !argument.is_equivalent_to(default.as_ref()) {
                break;
            }
            arguments.pop();
        }
        if arguments.len() == adt.type_arguments.len() {
            return ty.clone();
        }
        Ty::new(TyKind::Adt(TyAdt {
            type_arguments: arguments
                .into_iter()
                .map(|(argument, _)| argument.clone())
                .collect(),
            ..adt.clone()
        }))
    }
}

impl TypeVisitor for ImportSubjectsVisitor<'_> {
    fn visit_ty(&mut self, ty: &Ty) -> bool {
        if self.use_aliases
            && let Some(alias) = ty.aliased_by()
        {
            self.result.insert(alias.element.clone().into());
            return true;
        }

        match ty.kind() {
            TyKind::Adt(adt) => {
                self.result.insert(match &adt.item {
                    AnyRsStructOrEnumItemElement::StructItem(item) => item.clone().into(),
                    AnyRsStructOrEnumItemElement::EnumItem(item) => item.clone().into(),
                });
                if self.skip_unchanged_default_generic_arguments {
                    return self
                        .adt_without_unchanged_defaults(ty, adt)
                        .super_visit_with(self);
                }
            }
            TyKind::Anon(anon) => {
                let traits = anon.traits.iter().map(|it| it.element.clone().into());
                self.result.extend(traits);
            }
            TyKind::TraitObject(object) => {
                let traits = object.traits.iter().map(|it| it.element.clone().into());
                self.result.extend(traits);
            }
            TyKind::Projection(projection) => {
                self.result.insert(projection.trait_.element.clone().into());
                self.result.insert(projection.target.element.clone().into());
            }
            _ => {}
        }
        ty.super_visit_with(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TypeReferencesInfo {
    /// Unresolved items that should be imported.
    pub to_import: IndexSet<AnyRsQualifiedNamedElement, FxBuildHasher>,
    /// Unresolved items that can't be imported.
    pub to_qualify: IndexSet<AnyRsQualifiedNamedElement, FxBuildHasher>,
}
