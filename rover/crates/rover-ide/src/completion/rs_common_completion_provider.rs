//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsCommonCompletionProvider.kt

use std::sync::Arc;

use indexmap::IndexMap;
use parking_lot::RwLock;
use rover_base::openapiext::Testmark;
use rover_base::settings::RsCodeInsightSettings;
use rover_base::stdext::MultiMap;
use rover_base::text::{TextRange, TextSize};
use rover_base::user_data::Key;
use rover_core::import::{
    ImportCandidate, ImportCandidatesCollector, ImportContext, ImportContextExt, Type,
};
use rover_core::lang_core::DbPsiPattern;
use rover_core::lang_core::rs_psi_pattern::RsPsiPattern;
use rover_core::macros::rs_expanded_element::RsExpandedElementSyntaxTokenExt;
use rover_core::psi::completion_utils::{
    original_element, original_file, safe_get_original_or_self,
};
use rover_core::psi::custom_attributes::CustomAttributes;
use rover_core::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode,
};
use rover_core::psi::ext::{
    AnyRsFieldDecl, AnyRsMethodOrField, AnyRsOuterAttributeOwner, AnyRsStructOrEnumItemElement,
    AnyRsTraitOrImpl, PathResolveStatus, RsAbstractableExt, RsElementPsiElementExt, RsEnumItemExt,
    RsFunctionExt, RsGenericDeclarationExt, RsMethodOrFieldExt, RsModExt, RsNamedElement,
    RsPathExt, RsReferenceElement, RsReferenceElementBase, RsTraitOrImpl, RsTypeDeclarationElement,
    RsUseSpeckExt, RsVisibilityRsVisibleExt, filter_in_scope,
};
use rover_core::psi::rs_code_fragment::{CodeFragmentKind, RsCodeFragment};
use rover_core::psi::rs_code_fragment_factory::RsCodeFragmentFactory;
use rover_core::psi::rs_file::RsFileBase;
use rover_core::psi::rs_proc_macro_psi_util::RsProcMacroPsiUtil;
use rover_core::resolve::ref_::{AnyDotExprResolveVariant, MethodResolveVariant};
use rover_core::resolve::{
    AnyScopeEntry, ENUM_VARIANT_NS, ImplLookup, ProcessorsRsOuterAttributeOwnerExt,
    ProcessorsRsResolveProcessorBaseExt, RsResolveProcessor, RsResolveProcessorBase, ScopeEntry,
    SimpleScopeEntry, TYPES, TYPES_N_VALUES_N_MACROS, TraitImplSource, create_processor,
    filter_attribute_proc_macros, filter_completion_variants_by_visibility,
    filter_not_attribute_and_derive_proc_macros, filter_not_cfg_disabled_items_and_test_functions,
    process_assoc_type_variants_rs_assoc_type_binding, process_assoc_type_variants_rs_trait_item,
    process_dot_expr_resolve_variants, process_extern_crate_resolve_variants,
    process_label_resolve_variants, process_lifetime_resolve_variants,
    process_macro_call_path_resolve_variants, process_macro_reference_variants,
    process_method_call_expr_resolve_variants, process_mod_decl_resolve_variants,
    process_pat_binding_resolve_variants, process_path_resolve_variants,
    process_proc_macro_resolve_variants, process_struct_literal_field_resolve_variants,
    process_unresolved_imports,
};
use rover_core::types::ExtensionsRsElementExt;
use rover_core::types::Substitution;
use rover_core::types::TraitRef;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::infer::ExpectedType;
use rover_core::types::infer::fold::FoldExt;
use rover_core::types::ty::{Ty, TyKind, TyPrimitive, TyTypeParameter};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsAssocTypeBinding, RsEnumItem, RsEnumVariant, RsExpr, RsExternCrateItem, RsLabel, RsLifetime,
    RsMacroReference, RsMetaItem, RsModDeclItem, RsPatBinding, RsPath, RsStructLiteralField,
    RsTraitItem, RsTypeAlias, RsTypeParameter, RsVisRestriction,
};
use rover_syntax::literal::{RS_RAW_PREFIX, can_be_escaped};
use rover_syntax::names_validator::RsNamesValidator;
use rover_syntax::pattern::{ProcessingContext, psi_element};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;
use rover_syntax::token_set::TokenSet;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::completion::lookup_elements::{
    CompletionScopeEntry, LookupElementsInsertionContextExt, LookupElementsLookupElementExt,
    LookupElementsRsInferenceContextExt, RsDefaultInsertHandler, create_lookup_element_scope_entry,
};
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::completion::rs_lookup_element::{ElementKind, RsLookupElementProperties};
use crate::completion::rs_macro_completion_provider::FORCE_OUT_OF_SCOPE_COMPLETION;
use crate::formatter::CodeStyleSettings;
use crate::formatter::code_style_manager::reformat_editor;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertHandler, InsertionContext,
    LookupElement, OffsetKey,
};
use crate::framework::prefix_matcher::CamelHumpMatcher;
use crate::utils::import::import_utils::ImportUtilsImportCandidateExt;

/// The kinds of the elements implementing IntelliJ-Rust's `RsReferenceElement`.
const REFERENCE_ELEMENT_KINDS: TokenSet = TokenSet::new(&[
    SyntaxKind::PATH.raw(),
    SyntaxKind::LIFETIME.raw(),
    SyntaxKind::PAT_BINDING.raw(),
    SyntaxKind::PAT_FIELD_FULL.raw(),
    SyntaxKind::EXTERN_CRATE_ITEM.raw(),
    SyntaxKind::MOD_DECL_ITEM.raw(),
    SyntaxKind::BINARY_OP.raw(),
    SyntaxKind::STRUCT_LITERAL_FIELD.raw(),
    SyntaxKind::LABEL.raw(),
    SyntaxKind::INDEX_EXPR.raw(),
    SyntaxKind::MACRO_REFERENCE.raw(),
    SyntaxKind::FIELD_LOOKUP.raw(),
    SyntaxKind::METHOD_CALL.raw(),
]);

/// Completes the references at the caret: paths, methods and fields, labels, lifetimes, etc.,
/// including the items that are not in scope yet (with an auto-import on insertion).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsCommonCompletionProvider;

impl CompletionProvider for RsCommonCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let position = &parameters.position;
        let Some(parent) = position.parent() else {
            return;
        };
        let reference_element = PsiNode::new(RsNode::from(parent));
        if reference_element.reference_name_element(db).as_ref() != Some(position) {
            return;
        }
        let Some(element) = AnyRsElement::from_psi_node(reference_element) else {
            return;
        };

        // The names of all paths that have been added to the `result` by this provider.
        let mut processed_path_elements = MultiMap::new();

        let path = element.cast::<PsiNode<RsPath>>();
        if path.is_some()
            && let Some(vis_restriction) = element
                .context(db)
                .and_then(|it| it.cast::<RsVisRestriction>())
            && vis_restriction.syntax_node(db).in_().is_none()
        {
            return;
        }

        let context = RsCompletionContext::new(
            db,
            Some(element.clone()),
            get_expected_type_for_enclosing_path_or_dot_expr(db, &element),
            RsPsiPattern::simple_path_pattern().accepts(&parameters.position_element()),
        );

        RsCommonCompletionProvider::add_completion_variants(
            db,
            &element,
            result,
            &context,
            &mut processed_path_elements,
        );

        if let Some(method_or_field) = element.cast::<AnyRsMethodOrField>() {
            RsCommonCompletionProvider::add_method_and_field_completion(
                db,
                &method_or_field,
                result,
                &context,
            );
        }

        if let Some(path) = path
            && code_insight_settings(db).suggest_out_of_scope_items
        {
            let limit = parameters.out_of_scope_items_limit;
            let is_prefix_required = limit.is_some() && result.prefix_matcher().prefix().is_empty();
            if context.is_simple_path && !path.is_inside_doc_link(db) && !is_prefix_required {
                RsCommonCompletionProvider::add_completions_for_out_of_scope_items(
                    db,
                    position,
                    &path,
                    result,
                    &processed_path_elements,
                    context.expected_ty.as_ref(),
                    limit.unwrap_or(usize::MAX),
                );
            }

            if processed_path_elements.is_empty() {
                RsCommonCompletionProvider::add_completions_for_out_of_scope_first_path_segment(
                    db, &path, result, &context,
                );
            }
        }
    }
}

impl RsCompletionProvider for RsCommonCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        psi_element()
            .with_parent(psi_element().with_element_type_in(REFERENCE_ELEMENT_KINDS))
            .into()
    }
}

impl RsCommonCompletionProvider {
    /// Adds the variants the reference `element` can resolve to; the names and elements of the
    /// added paths are recorded in `processed_elements`.
    pub fn add_completion_variants(
        db: &RoverDb,
        element: &AnyRsElement,
        result: &mut CompletionResultSet,
        context: &RsCompletionContext<'_>,
        processed_elements: &mut MultiMap<SmolStr, AnyRsElement>,
    ) {
        let mut unresolved_imports_result = result.with_relevance_sorter(result.sorter().clone());
        let mut collector = CompletionVariantsCollector {
            db,
            result,
            context,
        };
        {
            let mut processor =
                filter_not_cfg_disabled_items_and_test_functions(db, &mut collector);
            if let Some(binding) = element.cast::<PsiNode<RsAssocTypeBinding>>() {
                process_assoc_type_variants_rs_assoc_type_binding(db, &binding, &mut processor);
            } else if let Some(item) = element.cast::<PsiNode<RsExternCrateItem>>() {
                process_extern_crate_resolve_variants(db, &item, true, &mut processor);
            } else if let Some(label) = element.cast::<PsiNode<RsLabel>>() {
                let in_cont_expr = label
                    .parent(db)
                    .is_some_and(|it| it.kind() == SyntaxKind::CONT_EXPR);
                let mut without_labels_from_blocks =
                    processor.wrap_with_filter(|e: &AnyScopeEntry| {
                        !(in_cont_expr
                            && e.element()
                                .parent(db)
                                .is_some_and(|it| it.kind() == SyntaxKind::BLOCK_EXPR))
                    });
                process_label_resolve_variants(db, &label, &mut without_labels_from_blocks, false);
            } else if let Some(lifetime) = element.cast::<PsiNode<RsLifetime>>() {
                process_lifetime_resolve_variants(db, &lifetime, &mut processor);
            } else if let Some(reference) = element.cast::<PsiNode<RsMacroReference>>() {
                process_macro_reference_variants(db, &reference, &mut processor);
            } else if let Some(mod_decl) = element.cast::<PsiNode<RsModDeclItem>>() {
                process_mod_decl_resolve_variants(db, &mod_decl, &mut processor);
            } else if let Some(binding) = element.cast::<PsiNode<RsPatBinding>>() {
                process_pat_binding_resolve_variants(db, &binding, true, &mut processor);
            } else if let Some(field) = element.cast::<PsiNode<RsStructLiteralField>>() {
                process_struct_literal_field_resolve_variants(db, &field, true, &mut processor);
            } else if let Some(path) = element.cast::<PsiNode<RsPath>>() {
                let mut processor2 = add_processed_path_name(&mut processor, processed_elements);
                RsCommonCompletionProvider::process_path_variants(db, &path, &mut *processor2);
                RsCommonCompletionProvider::process_unresolved_imports(
                    db,
                    &path,
                    &mut unresolved_imports_result,
                    context,
                );
            }
        }
    }

    fn process_path_variants(
        db: &RoverDb,
        element: &PsiNode<RsPath>,
        processor: &mut RsResolveProcessor<'_>,
    ) {
        let parent = element.parent(db);
        let parent_kind = parent.as_ref().map(|it| it.kind());
        match parent_kind {
            Some(SyntaxKind::MACRO_CALL) => {
                let mut filtered = filter_not_attribute_and_derive_proc_macros(db, processor);
                process_macro_call_path_resolve_variants(db, element, true, &mut filtered);
            }
            Some(SyntaxKind::META_ITEM) => {
                // Derive is handled by `RsDeriveCompletionProvider`
                let Some(meta_item) = parent.as_ref().and_then(|it| it.cast::<RsMetaItem>()) else {
                    return;
                };
                if !RsProcMacroPsiUtil::can_be_proc_macro_attribute_call(
                    db,
                    &meta_item,
                    &CustomAttributes::default(),
                ) {
                    return;
                }
                let mut filtered = filter_attribute_proc_macros(db, processor);
                process_proc_macro_resolve_variants(db, element, &mut filtered, true);
            }
            // Handled by `RsVisRestrictionCompletionProvider`
            Some(SyntaxKind::VIS_RESTRICTION)
                if parent
                    .as_ref()
                    .and_then(|it| it.cast::<RsVisRestriction>())
                    .is_some_and(|it| it.syntax_node(db).in_().is_none()) => {}
            _ => {
                let lookup = ImplLookup::relative_to(db, element);
                let mut by_trait_bounds = filter_path_completion_variants_by_trait_bounds(
                    deduplicate_path_completion_variants(db, Box::new(ByRef(processor))),
                    &lookup,
                );
                let mut without_proc_macros;
                let filtered: &mut RsResolveProcessor<'_> =
                    if parent_kind == Some(SyntaxKind::USE_SPECK) {
                        &mut *by_trait_bounds
                    } else {
                        without_proc_macros =
                            filter_not_attribute_and_derive_proc_macros(db, &mut *by_trait_bounds);
                        &mut without_proc_macros
                    };
                // Filters are applied in reverse order (the last filter is applied first)
                let context = AnyRsElement::from(element.clone());
                let mut by_visibility =
                    filter_completion_variants_by_visibility(db, &context, filtered);
                let filtered = filter_assoc_types(db, element, Box::new(ByRef(&mut by_visibility)));
                let filtered = filter_vis_restriction_paths(db, element, filtered);
                let mut filtered = filter_trait_ref_paths(db, element, filtered);

                // `RsPathExpr` can become a macro by adding a trailing `!`, so macros are completed
                // too. A type-qualified path (`<T as Trait>::`) can't name a macro.
                if parent_kind == Some(SyntaxKind::PATH_EXPR)
                    && element.type_qual(db).is_none()
                    && !(element.has_colon_colon(db) && element.is_at_least_edition_2018(db))
                {
                    process_macro_call_path_resolve_variants(db, element, true, &mut *filtered);
                }

                let possible_type_args = parent.as_ref().and_then(|it| it.parent(db));
                if let Some(possible_type_args) = possible_type_args
                    && possible_type_args.kind() == SyntaxKind::TYPE_ARGUMENT_LIST
                {
                    let trait_ = possible_type_args
                        .parent(db)
                        .and_then(|it| it.cast::<RsPath>())
                        .and_then(|it| RsReferenceElement::reference(&it, db))
                        .and_then(|it| it.resolve(db))
                        .and_then(|it| it.cast::<PsiNode<RsTraitItem>>());
                    if let Some(trait_) = trait_ {
                        process_assoc_type_variants_rs_trait_item(db, &trait_, &mut *filtered);
                    }
                }

                process_path_resolve_variants(
                    db,
                    Some(&lookup),
                    element,
                    true,
                    true,
                    &mut *filtered,
                );
            }
        }
    }

    fn process_unresolved_imports(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
        result: &mut CompletionResultSet,
        context: &RsCompletionContext<'_>,
    ) {
        if !context.is_simple_path {
            return;
        }

        let mut unresolved_imports = FxHashSet::default();
        process_unresolved_imports(db, path, |use_speck| {
            if let Some(name) = use_speck.name_in_scope(db).filter(|it| it != "_") {
                unresolved_imports.insert(name);
            }
        });

        for unresolved_import in unresolved_imports {
            let element = LookupElement::create(unresolved_import).to_rs_lookup_element(
                RsLookupElementProperties {
                    element_kind: ElementKind::FromUnresolvedImport,
                    ..RsLookupElementProperties::default()
                },
            );
            result.add_element(element);
        }
    }

    pub fn add_method_and_field_completion(
        db: &RoverDb,
        element: &AnyRsMethodOrField,
        result: &mut CompletionResultSet,
        context: &RsCompletionContext<'_>,
    ) {
        let mut iter_method_info = IterMethodInfo::new(element.clone());
        let mut processor = MethodsAndFieldsCompletionProcessor {
            db,
            method_or_field: element.clone(),
            result,
            context,
        };
        {
            let mut with_iter_methods = processor
                .wrap_with_before_processing_handler(|entry| iter_method_info.process(entry));
            RsCommonCompletionProvider::add_method_and_field_completion_impl_rs_method_or_field(
                db,
                element,
                &mut with_iter_methods,
            );
        }

        let Some(iter_method_return_type) = iter_method_info.get_return_type(db, context) else {
            return;
        };
        RsCommonCompletionProvider::add_iterator_methods(
            db,
            element,
            &iter_method_return_type,
            context,
            &mut processor,
        );
    }

    fn add_method_and_field_completion_impl_rs_method_or_field(
        db: &RoverDb,
        element: &AnyRsMethodOrField,
        processor: &mut dyn RsResolveProcessorBase<AnyDotExprResolveVariant>,
    ) {
        let receiver = safe_get_original_or_self(db, &element.receiver(db));
        let lookup = ImplLookup::relative_to(db, &receiver);
        let receiver_ty = receiver.type_(db);
        RsCommonCompletionProvider::add_method_and_field_completion_impl_ty(
            db,
            &receiver_ty,
            element,
            &lookup,
            processor,
        );
    }

    fn add_method_and_field_completion_impl_ty(
        db: &RoverDb,
        receiver_ty: &Ty,
        element: &AnyRsMethodOrField,
        lookup: &ImplLookup<'_>,
        processor: &mut dyn RsResolveProcessorBase<AnyDotExprResolveVariant>,
    ) {
        let processor: Box<dyn RsResolveProcessorBase<AnyDotExprResolveVariant> + '_> =
            Box::new(ByRef(processor));
        let processor = deduplicate_method_completion_variants(db, processor);
        let processor =
            filter_method_completion_variants_by_trait_bounds(lookup, receiver_ty, processor);
        let processor =
            ImportCandidatesCollector::filter_accessible_traits_dot_expr(db, element, processor);
        let context = AnyRsElement::from(element.clone());
        let mut processor =
            filter_dot_expr_completion_variants_by_visibility(db, &context, processor);

        match element {
            AnyRsMethodOrField::MethodCall(_) => {
                let mut method_processor =
                    processor.wrap_with_mapper(AnyDotExprResolveVariant::Method);
                process_method_call_expr_resolve_variants(
                    db,
                    lookup,
                    receiver_ty,
                    &context,
                    &mut method_processor,
                );
            }
            AnyRsMethodOrField::FieldLookup(_) => {
                process_dot_expr_resolve_variants(
                    db,
                    lookup,
                    receiver_ty,
                    &context,
                    &mut *processor,
                );
            }
        }
    }

    /// Adds `.iter().method()` variants for the methods of the iterator returned by `.iter()`.
    fn add_iterator_methods(
        db: &RoverDb,
        element: &AnyRsMethodOrField,
        iter_method_return_type: &Ty,
        context: &RsCompletionContext<'_>,
        original_processor: &mut MethodsAndFieldsCompletionProcessor<'_, '_>,
    ) {
        let Some(lookup) = context.lookup() else {
            return;
        };
        let mut processor = DotExprProcessor(|entry: AnyDotExprResolveVariant| {
            let AnyDotExprResolveVariant::Method(entry) = entry else {
                return false;
            };
            let entry_with_iter_prefix = MethodResolveVariant {
                name: SmolStr::new(format!("iter().{}", entry.name)),
                ..entry
            };
            original_processor.process(AnyDotExprResolveVariant::Method(entry_with_iter_prefix))
        });
        RsCommonCompletionProvider::add_method_and_field_completion_impl_ty(
            db,
            iter_method_return_type,
            element,
            lookup,
            &mut processor,
        );
    }

    fn add_completions_for_out_of_scope_items(
        db: &RoverDb,
        position: &SyntaxToken,
        path: &PsiNode<RsPath>,
        result: &mut CompletionResultSet,
        processed_path_elements: &MultiMap<SmolStr, AnyRsElement>,
        expected_ty: Option<&ExpectedType>,
        limit: usize,
    ) {
        if let Some(original_root) = original_file_root(db, position) {
            // Forced if delegated from `RsPartialMacroArgumentCompletionProvider`
            let ignore_code_fragment = RsCodeFragment::from_root(&original_root)
                .is_some_and(|it| it.kind() == CodeFragmentKind::Expression)
                && original_root
                    .tree_root()
                    .user_data()
                    .get(&FORCE_OUT_OF_SCOPE_COMPLETION)
                    .is_none_or(|it| !*it);
            if ignore_code_fragment {
                return;
            }
        }

        // Present if the completion is delegated from the body of a macro call
        let position_in_macro_argument = position.find_element_expanded_from(db, true);

        // Checks that the macro call and the expanded element are located in the same module
        if let Some(position_in_macro_argument) = position_in_macro_argument
            && !RsCommonCompletionProvider::is_in_same_rust_mod(
                db,
                &position_in_macro_argument.into(),
                &position.clone().into(),
            )
        {
            return;
        }

        if TyPrimitive::from_path(db, path, true, None).is_some() {
            return;
        }
        if let Some(meta_item) = path.parent(db).and_then(|it| it.cast::<RsMetaItem>())
            && !RsProcMacroPsiUtil::can_be_proc_macro_attribute_call(
                db,
                &meta_item,
                &CustomAttributes::default(),
            )
        {
            return;
        }
        RsCommonCompletionProviderTestmarks::OUT_OF_SCOPE_ITEMS_COMPLETION.hit();

        let context =
            RsCompletionContext::new(db, Some(path.clone().into()), expected_ty.cloned(), true);
        let Some(import_context) = ImportContext::from_rs_path(db, path, Type::Completion) else {
            return;
        };
        let candidates = ImportCandidatesCollector::get_completion_candidates(
            db,
            &import_context,
            |names| sort_matching(result.prefix_matcher(), names),
            processed_path_elements,
        );

        let path_element = AnyRsElement::from(path.clone());
        let context_mod = path.containing_mod(db);

        // The candidates are sorted by how well they match the prefix
        for candidate in candidates.iter().take(limit) {
            let item = AnyRsElement::from(candidate.item.clone());
            if let Some(context_mod) = &context_mod
                && let Some(owner) = item.cast::<AnyRsOuterAttributeOwner>()
                && owner.should_hide_element_in_completion(db, &path_element, context_mod)
            {
                continue;
            }
            let scope_entry = SimpleScopeEntry::new(
                candidate.item_name().clone(),
                item.clone(),
                TYPES_N_VALUES_N_MACROS,
            );

            if let Some(enum_item) = item.cast::<PsiNode<RsEnumItem>>()
                && expected_adt_item(context.expected_ty.as_ref())
                    == adt_item(&enum_item.declared_type(db))
            {
                let variants = collect_variants_for_enum_completion(
                    db,
                    &enum_item,
                    &context,
                    &scope_entry.subst,
                    Some(candidate),
                );
                result.add_all_elements(variants);
            }

            let lookup_element =
                RsCommonCompletionProvider::create_lookup_element_with_import_candidate(
                    db,
                    scope_entry.into(),
                    &context,
                    candidate,
                );
            result.add_element(lookup_element);
        }
    }

    /// Adds completions for the case `HashMap::/*caret*/` where `HashMap` is not imported.
    fn add_completions_for_out_of_scope_first_path_segment(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
        result: &mut CompletionResultSet,
        context: &RsCompletionContext<'_>,
    ) {
        let Some(qualifier) = path.path(db) else {
            return;
        };
        let is_applicable_path = qualifier.path(db).is_none()
            && qualifier.type_qual(db).is_none()
            && !qualifier.has_colon_colon(db)
            && qualifier.resolve_status(db) == PathResolveStatus::Unresolved;
        if !is_applicable_path {
            return;
        }

        // `Type::Completion` isn't used because the first segment of the 2-segment path is
        // imported, so the namespace filter must not be relaxed
        let Some(import_context) = ImportContext::from_rs_path(db, &qualifier, Type::AutoImport)
        else {
            return;
        };

        let Some(reference_name) = RsReferenceElementBase::reference_name(&qualifier, db) else {
            return;
        };
        let mut item_to_candidates: IndexMap<AnyRsElement, Vec<ImportCandidate>> = IndexMap::new();
        for candidate in
            ImportCandidatesCollector::get_import_candidates(db, &import_context, &reference_name)
        {
            item_to_candidates
                .entry(candidate.item.clone().into())
                .or_default()
                .push(candidate);
        }

        let path_element = AnyRsElement::from(path.clone());
        let path_text = path.text(db);
        let parsing_mode = path.path_parsing_mode(db);
        let namespaces = path.allowed_namespaces(db, true, path.parent(db).as_ref());
        let factory = RsCodeFragmentFactory::new(db);
        for candidates in item_to_candidates.values() {
            // All use paths here resolve to the same item, so the first one is enough
            let first_use_path = candidates[0].info.use_path();

            let Some(new_path) = factory.create_path_in_tmp_mod(
                &path_text,
                &import_context.root_mod,
                parsing_mode,
                namespaces,
                first_use_path,
                None,
            ) else {
                continue;
            };

            let mut collector = create_processor(|e| {
                for candidate in candidates {
                    result.add_element(
                        RsCommonCompletionProvider::create_lookup_element_with_import_candidate(
                            db,
                            e.clone().into(),
                            context,
                            candidate,
                        ),
                    );
                }
            });
            let mut not_cfg_disabled =
                filter_not_cfg_disabled_items_and_test_functions(db, &mut collector);
            let mut processor =
                filter_completion_variants_by_visibility(db, &path_element, &mut not_cfg_disabled);
            RsCommonCompletionProvider::process_path_variants(db, &new_path, &mut processor);
        }
    }

    fn create_lookup_element_with_import_candidate(
        db: &RoverDb,
        scope_entry: CompletionScopeEntry,
        context: &RsCompletionContext<'_>,
        candidate: &ImportCandidate,
    ) -> LookupElement {
        let element = scope_entry.element();
        let import_candidate = candidate.clone();
        let insert_handler = move |context: &mut InsertionContext<'_>, item: &LookupElement| {
            RsDefaultInsertHandler.handle_insert_rs_element(
                &element,
                item.lookup_string(),
                context,
                item,
            );
            context.import(&import_candidate);
        };
        create_lookup_element_scope_entry(
            db,
            scope_entry,
            context,
            Some(candidate.info.use_path()),
            Arc::new(insert_handler),
        )
        .with_import_candidate(candidate.clone())
    }

    fn is_in_same_rust_mod(
        db: &RoverDb,
        element1: &SyntaxElement,
        element2: &SyntaxElement,
    ) -> bool {
        containing_mod_of(db, element1) == containing_mod_of(db, element2)
    }
}

/// The containing module of the innermost Rust element among the element and its contexts.
fn containing_mod_of(db: &RoverDb, element: &SyntaxElement) -> Option<AnyRsMod> {
    let node = match element {
        SyntaxElement::Node(node) => node.clone(),
        SyntaxElement::Token(token) => token.parent()?,
    };
    PsiNode::new(RsNode::from(node))
        .context_or_self::<AnyRsElement>(db)?
        .containing_mod(db)
}

/// The root of the file the completion copy containing `position` was made from, or the root
/// of the tree of `position` if it is not a copy.
fn original_file_root(db: &RoverDb, position: &SyntaxToken) -> Option<SyntaxNode> {
    let parent = position.parent()?;
    match original_file(&parent) {
        Some(original) => original.root.try_syntax(db),
        None => Some(parent.root()),
    }
}

/// The names matching the prefix of `matcher`: the start matches first, each group sorted
/// case-insensitively, IntelliJ's `PrefixMatcher.sortMatching`.
fn sort_matching(matcher: &CamelHumpMatcher, names: &FxHashSet<SmolStr>) -> Vec<SmolStr> {
    if matcher.prefix().is_empty() {
        return names.iter().cloned().collect();
    }
    let mut sorted: Vec<SmolStr> = names
        .iter()
        .filter(|name| matcher.prefix_matches(name))
        .cloned()
        .collect();
    sorted.sort_by(|a, b| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
    let (start_matches, other_matches): (Vec<SmolStr>, Vec<SmolStr>) = sorted
        .into_iter()
        .partition(|name| matcher.is_start_match(name));
    start_matches.into_iter().chain(other_matches).collect()
}

fn code_insight_settings(db: &RoverDb) -> RsCodeInsightSettings {
    match db.try_service::<RwLock<RsCodeInsightSettings>>() {
        Some(settings) => settings.read().clone(),
        None => RsCodeInsightSettings::default(),
    }
}

fn expected_adt_item(expected_ty: Option<&ExpectedType>) -> Option<AnyRsStructOrEnumItemElement> {
    adt_item(&expected_ty?.ty.strip_references())
}

fn adt_item(ty: &Ty) -> Option<AnyRsStructOrEnumItemElement> {
    match ty.kind() {
        TyKind::Adt(adt) => Some(adt.item.clone()),
        _ => None,
    }
}

/// Collects the `.iter()` methods so that the methods of the returned iterator can be completed
/// as `.iter().method()`.
struct IterMethodInfo {
    element: AnyRsMethodOrField,
    entries: Vec<MethodResolveVariant>,
}

impl IterMethodInfo {
    fn new(element: AnyRsMethodOrField) -> IterMethodInfo {
        IterMethodInfo {
            element,
            entries: Vec::new(),
        }
    }

    fn process(&mut self, entry: &AnyDotExprResolveVariant) {
        if let AnyDotExprResolveVariant::Method(entry) = entry
            && entry.name == "iter"
        {
            self.entries.push(entry.clone());
        }
    }

    /// The return type of the single `.iter()` method that doesn't require importing a trait,
    /// if it implements `Iterator`.
    fn get_return_type(&self, db: &RoverDb, context: &RsCompletionContext<'_>) -> Option<Ty> {
        let required_traits: FxHashSet<PsiNode<RsTraitItem>> = self
            .entries
            .iter()
            .filter_map(|it| it.source.required_trait_in_scope(db))
            .collect();
        let traits_in_scope: FxHashSet<PsiNode<RsTraitItem>> =
            filter_in_scope(db, required_traits, &self.element)
                .into_iter()
                .collect();
        let mut matching = self.entries.iter().filter(|it| {
            it.source
                .required_trait_in_scope(db)
                .is_none_or(|trait_| traits_in_scope.contains(&trait_))
        });
        let entry = matching.next()?;
        if matching.next().is_some() {
            return None;
        }

        let lookup = context.lookup()?;
        let subst = lookup
            .ctx()
            .get_substitution(&CompletionScopeEntry::from(entry.clone()));
        let return_type = entry
            .element
            .raw_return_type(db)
            .substitute_and_normalize_or_unknown(&subst, lookup.ctx(), lookup, 0);

        if return_type.is_unknown() || return_type.is_unit() {
            return None;
        }
        let iterator = lookup.items().iterator(db)?;
        let trait_ref = TraitRef::new(return_type.clone(), iterator.with_subst(db, &[]));
        if !lookup.can_select_with_deref(&trait_ref, 0) {
            return None;
        }

        Some(return_type)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RsCommonCompletionProviderTestmarks;

impl RsCommonCompletionProviderTestmarks {
    pub const OUT_OF_SCOPE_ITEMS_COMPLETION: Testmark =
        Testmark::new("RsCommonCompletionProviderTestmarks.OutOfScopeItemsCompletion");
}

/// The context completion items are created in.
#[derive(Debug, Clone)]
pub struct RsCompletionContext<'db> {
    pub context: Option<AnyRsElement>,
    pub expected_ty: Option<ExpectedType>,
    pub is_simple_path: bool,
    lookup: Option<ImplLookup<'db>>,
}

impl<'db> RsCompletionContext<'db> {
    pub fn new(
        db: &'db RoverDb,
        context: Option<AnyRsElement>,
        expected_ty: Option<ExpectedType>,
        is_simple_path: bool,
    ) -> RsCompletionContext<'db> {
        let lookup = context.as_ref().map(|context| context.impl_lookup(db));
        RsCompletionContext {
            context,
            expected_ty,
            is_simple_path,
            lookup,
        }
    }

    pub fn lookup(&self) -> Option<&ImplLookup<'db>> {
        self.lookup.as_ref()
    }
}

/// Forwards to a borrowed processor, to wrap it into the filters taking boxed processors.
struct ByRef<'a, P: ?Sized>(&'a mut P);

impl<T: ScopeEntry, P: RsResolveProcessorBase<T> + ?Sized> RsResolveProcessorBase<T>
    for ByRef<'_, P>
{
    fn process(&mut self, entry: T) -> bool {
        self.0.process(entry)
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        self.0.names()
    }
}

/// Passes only the entries accepted by `filter` to the owned processor.
struct BoxedFilter<'a, T, F> {
    original: Box<dyn RsResolveProcessorBase<T> + 'a>,
    filter: F,
}

impl<T: ScopeEntry, F: FnMut(&T) -> bool> RsResolveProcessorBase<T> for BoxedFilter<'_, T, F> {
    fn process(&mut self, entry: T) -> bool {
        (self.filter)(&entry) && self.original.process(entry)
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        self.original.names()
    }
}

fn wrap_boxed_with_filter<'a, T: ScopeEntry + 'a>(
    original: Box<dyn RsResolveProcessorBase<T> + 'a>,
    filter: impl FnMut(&T) -> bool + 'a,
) -> Box<dyn RsResolveProcessorBase<T> + 'a> {
    Box::new(BoxedFilter { original, filter })
}

/// A processor of dot expression variants accepting all names.
struct DotExprProcessor<F>(F);

impl<F: FnMut(AnyDotExprResolveVariant) -> bool> RsResolveProcessorBase<AnyDotExprResolveVariant>
    for DotExprProcessor<F>
{
    fn process(&mut self, entry: AnyDotExprResolveVariant) -> bool {
        (self.0)(entry)
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        None
    }
}

/// Ignores the items that are not ancestor modules of `path` in path completion inside a
/// visibility restriction: `pub(in <here>)`.
fn filter_vis_restriction_paths<'a>(
    db: &'a RoverDb,
    path: &PsiNode<RsPath>,
    processor: Box<RsResolveProcessor<'a>>,
) -> Box<RsResolveProcessor<'a>> {
    let in_vis_restriction = path
        .parent(db)
        .is_some_and(|it| it.kind() == SyntaxKind::VIS_RESTRICTION);
    if !in_vis_restriction {
        return processor;
    }
    let allowed_modules = path
        .containing_mod(db)
        .map(|it| it.super_mods(db))
        .unwrap_or_default();
    wrap_boxed_with_filter(processor, move |it: &AnyScopeEntry| {
        it.element()
            .cast::<AnyRsMod>()
            .is_some_and(|it| allowed_modules.contains(&it))
    })
}

/// Ignores the items that are not traits (or modules, which could lead to traits) inside trait
/// refs: `impl /*here*/ for <type>`, `fn foo<T: /*here*/>() {}`.
fn filter_trait_ref_paths<'a>(
    db: &'a RoverDb,
    path: &PsiNode<RsPath>,
    processor: Box<RsResolveProcessor<'a>>,
) -> Box<RsResolveProcessor<'a>> {
    let in_trait_ref = path
        .parent(db)
        .is_some_and(|it| it.kind() == SyntaxKind::TRAIT_REF);
    if !in_trait_ref {
        return processor;
    }
    wrap_boxed_with_filter(processor, |it: &AnyScopeEntry| {
        let element = it.element();
        element.kind() == SyntaxKind::TRAIT_ITEM || AnyRsMod::can_cast(element.raw_kind())
    })
}

fn filter_assoc_types<'a>(
    db: &'a RoverDb,
    path: &PsiNode<RsPath>,
    processor: Box<RsResolveProcessor<'a>>,
) -> Box<RsResolveProcessor<'a>> {
    let all_assoc_items_allowed = match path.path(db) {
        None => true,
        Some(qualifier) => {
            qualifier.has_cself(db)
                || RsReferenceElement::reference(&qualifier, db)
                    .and_then(|it| it.resolve(db))
                    .is_some_and(|it| it.cast::<PsiNode<RsTypeParameter>>().is_some())
        }
    };
    if all_assoc_items_allowed {
        return processor;
    }
    wrap_boxed_with_filter(processor, |it: &AnyScopeEntry| {
        !matches!(it, AnyScopeEntry::AssocItem(entry)
            if entry.element().cast::<PsiNode<RsTypeAlias>>().is_some())
    })
}

/// Filters the associated items by the trait bounds of their impls, evaluated for the receiver
/// type.
#[allow(clippy::mutable_key_type)]
fn filter_path_completion_variants_by_trait_bounds<'a, 'db: 'a>(
    processor: Box<RsResolveProcessor<'a>>,
    lookup: &ImplLookup<'db>,
) -> Box<RsResolveProcessor<'a>> {
    let lookup = lookup.clone();
    let mut cache: FxHashMap<TraitImplSource, bool> = FxHashMap::default();
    wrap_boxed_with_filter(processor, move |it: &AnyScopeEntry| {
        let AnyScopeEntry::AssocItem(entry) = it else {
            return true;
        };
        let Some(receiver) = entry.subst.get_ty_type_parameter(&TyTypeParameter::self_()) else {
            return true;
        };
        // Don't filter partially unknown types
        if receiver.contains_ty_of_class(Ty::is_unknown) {
            return true;
        }
        // Filter members by trait bounds (try to select all obligations for each impl).
        // Evaluation results are cached because members of the same impl are often
        // completed with the same receiver type
        *cache.entry(entry.source.clone()).or_insert_with(|| {
            lookup
                .ctx()
                .can_evaluate_bounds(&lookup, &entry.source, receiver)
        })
    })
}

#[allow(clippy::mutable_key_type)]
fn filter_method_completion_variants_by_trait_bounds<'a, 'db: 'a>(
    lookup: &ImplLookup<'db>,
    receiver: &Ty,
    processor: Box<dyn RsResolveProcessorBase<AnyDotExprResolveVariant> + 'a>,
) -> Box<dyn RsResolveProcessorBase<AnyDotExprResolveVariant> + 'a> {
    // Don't filter partially unknown types
    if receiver.contains_ty_of_class(Ty::is_unknown) {
        return processor;
    }

    let lookup = lookup.clone();
    let mut cache: FxHashMap<(TraitImplSource, usize), bool> = FxHashMap::default();
    wrap_boxed_with_filter(processor, move |it: &AnyDotExprResolveVariant| {
        // Fields are just processed
        let AnyDotExprResolveVariant::Method(method) = it else {
            return true;
        };
        // Filter methods by trait bounds (try to select all obligations for each impl).
        // Evaluation results are cached because methods of the same impl are often
        // completed with the same receiver type
        *cache
            .entry((method.source.clone(), method.deref_count))
            .or_insert_with(|| {
                lookup
                    .ctx()
                    .can_evaluate_bounds(&lookup, &method.source, &method.self_ty)
            })
    })
}

/// There can be multiple impls of the same trait on different dereference levels. For example,
/// `Debug` is implemented for `str` and for `&str`, so the completion variants for both impls
/// are received, but they are identical for a user.
///
/// Deduplicates method completion variants by the method name and the trait. Should be applied
/// after [`filter_method_completion_variants_by_trait_bounds`].
fn deduplicate_method_completion_variants<'a>(
    db: &'a RoverDb,
    processor: Box<dyn RsResolveProcessorBase<AnyDotExprResolveVariant> + 'a>,
) -> Box<dyn RsResolveProcessorBase<AnyDotExprResolveVariant> + 'a> {
    let mut processed_names_and_traits: FxHashSet<(SmolStr, Option<PsiNode<RsTraitItem>>)> =
        FxHashSet::default();
    wrap_boxed_with_filter(processor, move |it: &AnyDotExprResolveVariant| {
        let AnyDotExprResolveVariant::Method(method) = it else {
            return true;
        };
        let trait_ = method.source.implemented_trait(db).map(|it| it.element);
        processed_names_and_traits.insert((method.name.clone(), trait_))
    })
}

/// The path counterpart of [`deduplicate_method_completion_variants`]: `Box::default` comes
/// from the `Default` impls of `Box<T>`, `Box<str>`, `Box<[T]>` and more, which are identical
/// for a user. Should be applied after [`filter_path_completion_variants_by_trait_bounds`].
fn deduplicate_path_completion_variants<'a>(
    db: &'a RoverDb,
    processor: Box<RsResolveProcessor<'a>>,
) -> Box<RsResolveProcessor<'a>> {
    let mut processed_names_and_traits: FxHashSet<(SmolStr, Option<PsiNode<RsTraitItem>>)> =
        FxHashSet::default();
    wrap_boxed_with_filter(processor, move |it: &AnyScopeEntry| {
        let AnyScopeEntry::AssocItem(entry) = it else {
            return true;
        };
        let trait_ = entry.source.implemented_trait(db).map(|it| it.element);
        processed_names_and_traits.insert((entry.name.clone(), trait_))
    })
}

/// Skips the methods and fields that are not visible from `context` or should be hidden in
/// completion.
fn filter_dot_expr_completion_variants_by_visibility<'a>(
    db: &'a RoverDb,
    context: &AnyRsElement,
    processor: Box<dyn RsResolveProcessorBase<AnyDotExprResolveVariant> + 'a>,
) -> Box<dyn RsResolveProcessorBase<AnyDotExprResolveVariant> + 'a> {
    // Private items are not filtered out in the debugger
    let is_debugger_fragment = matches!(
        context.containing_file(db),
        Some(RsFileBase::CodeFragment(fragment)) if fragment.is_debugger_fragment()
    );
    if is_debugger_fragment {
        return processor;
    }
    let context = context.clone();
    let context_mod = context.containing_mod(db);
    wrap_boxed_with_filter(processor, move |it: &AnyDotExprResolveVariant| {
        let element = it.element();
        if let Some(context_mod) = &context_mod
            && is_visible_element_from(db, &element, context_mod) == Some(false)
        {
            return false;
        }
        if !it.is_visible_from(db, &context) {
            return false;
        }
        if let Some(context_mod) = &context_mod
            && let Some(owner) = element.cast::<AnyRsOuterAttributeOwner>()
            && owner.should_hide_element_in_completion(db, &context, context_mod)
        {
            return false;
        }
        true
    })
}

/// Whether `element` is visible from `mod_`, or `None` if the element has no visibility.
fn is_visible_element_from(db: &RoverDb, element: &AnyRsElement, mod_: &AnyRsMod) -> Option<bool> {
    if let Some(it) = element.cast::<AnyRsMod>() {
        return Some(it.is_visible_from(db, mod_));
    }
    if let Some(it) = element.cast::<AnyRsItemElement>() {
        return Some(it.is_visible_from(db, mod_));
    }
    if let Some(it) = element.cast::<AnyRsFieldDecl>() {
        return Some(it.is_visible_from(db, mod_));
    }
    if let Some(it) = element.cast::<PsiNode<RsEnumVariant>>() {
        return Some(it.is_visible_from(db, mod_));
    }
    None
}

struct MethodsAndFieldsCompletionProcessor<'a, 'db> {
    db: &'a RoverDb,
    method_or_field: AnyRsMethodOrField,
    result: &'a mut CompletionResultSet,
    context: &'a RsCompletionContext<'db>,
}

impl RsResolveProcessorBase<AnyDotExprResolveVariant>
    for MethodsAndFieldsCompletionProcessor<'_, '_>
{
    fn process(&mut self, entry: AnyDotExprResolveVariant) -> bool {
        match entry {
            AnyDotExprResolveVariant::Field(_) => {
                self.result.add_element(create_lookup_element_scope_entry(
                    self.db,
                    entry.into(),
                    self.context,
                    None,
                    Arc::new(RsDefaultInsertHandler),
                ));
            }
            AnyDotExprResolveVariant::Method(method) => {
                if method.element.is_test(self.db) {
                    return false;
                }

                let method_or_field = self.method_or_field.clone();
                let resolve_variant = method.clone();
                let insert_handler =
                    move |context: &mut InsertionContext<'_>, item: &LookupElement| {
                        let trait_import_candidate = find_trait_import_candidate(
                            context.db,
                            &method_or_field,
                            &resolve_variant,
                        );
                        RsDefaultInsertHandler.handle_insert_rs_element(
                            &AnyRsElement::from(resolve_variant.element.clone()),
                            item.lookup_string(),
                            context,
                            item,
                        );
                        if let Some(candidate) = trait_import_candidate {
                            import_at_inserted_element(context, &candidate);
                        }
                    };
                self.result.add_element(create_lookup_element_scope_entry(
                    self.db,
                    AnyDotExprResolveVariant::Method(method).into(),
                    self.context,
                    None,
                    Arc::new(insert_handler),
                ));
            }
        }
        false
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        None
    }
}

fn find_trait_import_candidate(
    db: &RoverDb,
    method_or_field: &AnyRsMethodOrField,
    resolve_variant: &MethodResolveVariant,
) -> Option<ImportCandidate> {
    if !code_insight_settings(db).import_out_of_scope_items {
        return None;
    }
    let ancestor = method_or_field
        .ancestors(db)
        .skip(1)
        .find(|it| it.kind() == SyntaxKind::BLOCK || AnyRsMod::can_cast(it.raw_kind()))?;
    // `ImportCandidatesCollector::get_import_candidates_rs_element` expects the original scope
    // element for correct item filtering
    let scope = original_element(db, &AnyRsElement::from_psi_node(ancestor)?)?;
    let candidates = ImportCandidatesCollector::get_import_candidates_rs_element(
        db,
        &scope,
        std::slice::from_ref(resolve_variant),
    )?;
    let mut candidates = candidates.into_iter();
    let candidate = candidates.next()?;
    candidates.next().is_none().then_some(candidate)
}

fn add_processed_path_name<'a>(
    processor: &'a mut RsResolveProcessor<'_>,
    processed_path_elements: &'a mut MultiMap<SmolStr, AnyRsElement>,
) -> Box<RsResolveProcessor<'a>> {
    Box::new(
        processor.wrap_with_before_processing_handler(move |it: &AnyScopeEntry| {
            processed_path_elements.put_value(SmolStr::new(it.name()), it.element());
        }),
    )
}

fn get_expected_type_for_enclosing_path_or_dot_expr(
    db: &RoverDb,
    element: &AnyRsElement,
) -> Option<ExpectedType> {
    let end_offset = element.text_range().end();
    for ancestor in element.ancestors(db) {
        let ancestor_end_offset = ancestor.text_range().end();
        if end_offset < ancestor_end_offset {
            continue;
        }
        if end_offset > ancestor_end_offset {
            break;
        }
        if matches!(
            ancestor.kind(),
            SyntaxKind::PATH_EXPR | SyntaxKind::DOT_EXPR
        ) {
            return ancestor.cast::<RsExpr>()?.expected_type_coercable(db);
        }
    }
    None
}

/// The [`ImportCandidate`] of a lookup element, stored in its user data.
pub static IMPORT_CANDIDATE: Key<ImportCandidate> = Key::new("IMPORT_CANDIDATE");

pub trait RsCommonCompletionProviderLookupElementExt {
    fn with_import_candidate(self, candidate: ImportCandidate) -> LookupElement;
}

impl RsCommonCompletionProviderLookupElementExt for LookupElement {
    fn with_import_candidate(self, candidate: ImportCandidate) -> LookupElement {
        RsImportLookupElement::new(self, candidate).into()
    }
}

/// A lookup element together with the import candidate it inserts. Lookup elements with the
/// same element and lookup string that belong to different import candidates are distinct
/// items.
#[derive(Debug)]
pub struct RsImportLookupElement {
    pub delegate: LookupElement,
    pub candidate: ImportCandidate,
}

impl RsImportLookupElement {
    pub fn new(delegate: LookupElement, candidate: ImportCandidate) -> RsImportLookupElement {
        RsImportLookupElement {
            delegate,
            candidate,
        }
    }

    /// The import candidate of `element` if it was created from an [`RsImportLookupElement`].
    pub fn candidate_of(element: &LookupElement) -> Option<Arc<ImportCandidate>> {
        element.user_data().get(&IMPORT_CANDIDATE)
    }
}

impl From<RsImportLookupElement> for LookupElement {
    fn from(element: RsImportLookupElement) -> LookupElement {
        let RsImportLookupElement {
            delegate,
            candidate,
        } = element;
        delegate.user_data().put(&IMPORT_CANDIDATE, candidate);
        delegate
    }
}

/// The `Enum::Variant` completion items of the variants of `element`.
pub fn collect_variants_for_enum_completion(
    db: &RoverDb,
    element: &PsiNode<RsEnumItem>,
    context: &RsCompletionContext<'_>,
    substitution: &Substitution,
    candidate: Option<&ImportCandidate>,
) -> Vec<LookupElement> {
    enum_variant_lookup_elements(db, element, context, substitution, candidate)
        .into_iter()
        .map(|(_, lookup_element)| lookup_element)
        .collect()
}

/// The completion items of [`collect_variants_for_enum_completion`] with their variants.
fn enum_variant_lookup_elements(
    db: &RoverDb,
    element: &PsiNode<RsEnumItem>,
    context: &RsCompletionContext<'_>,
    substitution: &Substitution,
    candidate: Option<&ImportCandidate>,
) -> Vec<(PsiNode<RsEnumVariant>, LookupElement)> {
    let Some(enum_name) = element.name(db) else {
        return Vec::new();
    };
    let context_element = context.context.as_ref();
    let context_mod = context_element.and_then(|it| it.containing_mod(db));

    element
        .variants(db)
        .into_iter()
        .filter_map(|enum_variant| {
            let variant_name = enum_variant.name(db)?;

            if let (Some(context_element), Some(context_mod)) = (context_element, &context_mod)
                && AnyRsOuterAttributeOwner::from(enum_variant.clone())
                    .should_hide_element_in_completion(db, context_element, context_mod)
            {
                return None;
            }

            let scope_entry = SimpleScopeEntry {
                name: SmolStr::new(format!("{enum_name}::{variant_name}")),
                element: enum_variant.clone().into(),
                namespaces: ENUM_VARIANT_NS,
                subst: substitution.clone(),
            };
            let insert_handler = EnumVariantInsertHandler {
                enum_variant: enum_variant.clone(),
                enum_name: enum_name.clone(),
                variant_name,
                candidate: candidate.cloned(),
            };
            let lookup_element = create_lookup_element_scope_entry(
                db,
                scope_entry.into(),
                context,
                None,
                Arc::new(insert_handler),
            );
            let lookup_element = match candidate {
                Some(candidate) => lookup_element.with_import_candidate(candidate.clone()),
                None => lookup_element,
            };
            Some((enum_variant, lookup_element))
        })
        .collect()
}

/// Inserts `Enum::Variant` as if the variant was completed after an already typed `Enum::`.
struct EnumVariantInsertHandler {
    enum_variant: PsiNode<RsEnumVariant>,
    enum_name: SmolStr,
    variant_name: SmolStr,
    candidate: Option<ImportCandidate>,
}

impl InsertHandler for EnumVariantInsertHandler {
    fn handle_insert(&self, context: &mut InsertionContext<'_>, item: &LookupElement) {
        // Move the start offset from the enum to its variant to escape the variant
        let enum_start_offset = context.start_offset();
        let variant_start_offset =
            enum_start_offset + TextSize::of(self.enum_name.as_str()) + 2.into();
        context.add_offset(OffsetKey::START_OFFSET, variant_start_offset);
        RsDefaultInsertHandler.handle_insert_rs_element(
            &self.enum_variant.clone().into(),
            &self.variant_name,
            context,
            item,
        );

        // Escape the enum name if needed
        if !RsNamesValidator::is_identifier(&self.enum_name)
            && can_be_escaped(&self.enum_name)
            && let Err(error) = context
                .editor
                .insert_string(enum_start_offset, RS_RAW_PREFIX)
        {
            tracing::error!("failed to escape the enum name: {error}");
        }

        if let Some(candidate) = &self.candidate {
            context.import(candidate);
        }
    }
}

pub trait RsCommonCompletionProviderInsertionContextExt {
    /// Imports `candidate` if out-of-scope items are imported on completion.
    fn import(&mut self, candidate: &ImportCandidate);
}

impl RsCommonCompletionProviderInsertionContextExt for InsertionContext<'_> {
    fn import(&mut self, candidate: &ImportCandidate) {
        if code_insight_settings(self.db).import_out_of_scope_items {
            import_at_inserted_element(self, candidate);
        }
    }
}

/// Commits the document and imports `candidate` into the module of the inserted element.
fn import_at_inserted_element(context: &mut InsertionContext<'_>, candidate: &ImportCandidate) {
    let db = context.db;
    if let Err(error) = context.commit_document() {
        tracing::error!("failed to commit the document before importing: {error}");
        return;
    }
    let Some(element) = context.get_element_of_type::<AnyRsElement>(false) else {
        return;
    };
    let mut editor = SyntaxEditor::new(element.syntax(db));
    candidate.import(db, &mut editor, &element);
    let edit = editor.finish_text_edit();
    let Some(range) = edited_range(&edit) else {
        return;
    };
    if let Err(error) = context.editor.apply_edit(&edit) {
        tracing::error!("failed to insert the import: {error}");
        return;
    }
    // The code of an injected file is not reformatted: the indentation of its lines depends on
    // the host.
    if context.editor.injection_host().is_some() {
        return;
    }
    let settings = db
        .try_service::<CodeStyleSettings>()
        .unwrap_or_else(|| Arc::new(CodeStyleSettings::default()));
    if let Err(error) = reformat_editor(context.editor, Some(range), &settings) {
        tracing::error!("failed to reformat the import: {error}");
    }
}

/// The range of the text after applying `edit` that covers all its insertions.
pub(crate) fn edited_range(edit: &TextEdit) -> Option<TextRange> {
    let mut delta = 0i64;
    let mut range: Option<TextRange> = None;
    for indel in edit.iter() {
        let start = i64::from(u32::from(indel.delete.start())) + delta;
        let len = indel.insert.len() as i64;
        delta += len - i64::from(u32::from(indel.delete.len()));
        let indel_range = TextRange::at(TextSize::new(start as u32), TextSize::new(len as u32));
        range = Some(range.map_or(indel_range, |range| range.cover(indel_range)));
    }
    range
}

/// Runs `f` with a processor that adds a completion item for every scope entry it receives.
pub fn collect_completion_variants<'db>(
    db: &'db RoverDb,
    result: &mut CompletionResultSet,
    context: &RsCompletionContext<'db>,
    f: impl FnOnce(&mut RsResolveProcessor<'_>),
) {
    let mut processor = CompletionVariantsCollector {
        db,
        result,
        context,
    };
    f(&mut processor);
}

/// Adds the completion items of the scope entries it processes, together with the variants of
/// enums of the expected type and the associated types of `Self`.
pub struct CompletionVariantsCollector<'a, 'db> {
    db: &'a RoverDb,
    result: &'a mut CompletionResultSet,
    context: &'a RsCompletionContext<'db>,
}

impl RsResolveProcessorBase<AnyScopeEntry> for CompletionVariantsCollector<'_, '_> {
    fn process(&mut self, entry: AnyScopeEntry) -> bool {
        self.add_enum_variants_if_needed(&entry);
        self.add_associated_items_if_needed(&entry);

        self.result.add_element(create_lookup_element_scope_entry(
            self.db,
            entry.into(),
            self.context,
            None,
            Arc::new(RsDefaultInsertHandler),
        ));
        false
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        None
    }
}

impl CompletionVariantsCollector<'_, '_> {
    fn add_enum_variants_if_needed(&mut self, entry: &AnyScopeEntry) {
        let db = self.db;
        let Some(element) = entry.element().cast::<PsiNode<RsEnumItem>>() else {
            return;
        };

        let expected_type = expected_adt_item(self.context.expected_ty.as_ref());
        let actual_type = adt_item(&element.declared_type(db));

        let parent = self.context.context.as_ref();
        let context_pat = match parent {
            Some(parent) if parent.kind() == SyntaxKind::PATH => parent.context(db),
            Some(parent) => Some(parent.psi()),
            None => None,
        };
        let context_pat_kind = context_pat.as_ref().map(|it| it.kind());
        let context_is_pat = matches!(
            context_pat_kind,
            Some(SyntaxKind::PAT_BINDING | SyntaxKind::PAT_STRUCT | SyntaxKind::PAT_TUPLE_STRUCT)
        );

        if expected_type == actual_type || context_is_pat {
            let variants =
                enum_variant_lookup_elements(db, &element, self.context, entry.subst(), None);
            let filtered = variants
                .into_iter()
                .filter(|(variant, _)| match context_pat_kind {
                    Some(SyntaxKind::PAT_STRUCT) => variant.block_fields(db).is_some(),
                    Some(SyntaxKind::PAT_TUPLE_STRUCT) => variant.tuple_fields(db).is_some(),
                    _ => true,
                });
            self.result
                .add_all_elements(filtered.map(|(_, lookup_element)| lookup_element));
        }
    }

    fn add_associated_items_if_needed(&mut self, entry: &AnyScopeEntry) {
        let db = self.db;
        if entry.name() != "Self" {
            return;
        }
        let entry_trait = match entry.element().cast::<AnyRsTraitOrImpl>() {
            Some(AnyRsTraitOrImpl::TraitItem(trait_)) => trait_,
            Some(AnyRsTraitOrImpl::ImplItem(impl_)) => {
                let trait_ = impl_
                    .trait_ref(db)
                    .and_then(|it| it.path(db))
                    .and_then(|it| RsReferenceElement::reference(&it, db))
                    .and_then(|it| it.resolve(db))
                    .and_then(|it| it.cast::<PsiNode<RsTraitItem>>());
                let Some(trait_) = trait_ else {
                    return;
                };
                trait_
            }
            None => return,
        };

        let associated_types: Vec<LookupElement> = entry_trait
            .associated_types_transitively(db)
            .into_iter()
            .filter_map(|type_| {
                let name = type_.name(db)?;
                let type_alias: AnyRsElement = match type_.super_item(db) {
                    Some(super_item) => super_item.into(),
                    None => type_.into(),
                };
                Some(create_lookup_element_scope_entry(
                    db,
                    SimpleScopeEntry::new(SmolStr::new(format!("Self::{name}")), type_alias, TYPES)
                        .into(),
                    self.context,
                    None,
                    Arc::new(RsDefaultInsertHandler),
                ))
            })
            .collect();
        self.result.add_all_elements(associated_types);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sort_matching_puts_start_matches_first() {
        let matcher = CamelHumpMatcher::new("map", false);
        let names: FxHashSet<SmolStr> = ["hash_map", "map_err", "Map", "MapAccess", "vec"]
            .into_iter()
            .map(SmolStr::new)
            .collect();
        let sorted = sort_matching(&matcher, &names);
        assert!(!sorted.iter().any(|it| it == "vec"));
        assert!(sorted.iter().all(|it| matcher.prefix_matches(it)));
        let first_middle_match = sorted
            .iter()
            .position(|it| !matcher.is_start_match(it))
            .unwrap_or(sorted.len());
        assert!(
            sorted[first_middle_match..]
                .iter()
                .all(|it| !matcher.is_start_match(it))
        );
        let start_matches: Vec<&str> = sorted[..first_middle_match]
            .iter()
            .map(SmolStr::as_str)
            .collect();
        assert_eq!(start_matches, ["Map", "map_err", "MapAccess"]);
    }

    #[test]
    fn sort_matching_keeps_all_names_for_empty_prefix() {
        let matcher = CamelHumpMatcher::new("", true);
        let names: FxHashSet<SmolStr> = ["a", "b"].into_iter().map(SmolStr::new).collect();
        assert_eq!(sort_matching(&matcher, &names).len(), 2);
    }
}
