//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsCommonCompletionProvider.kt

use std::sync::Arc;

use rover_base::openapiext::Testmark;
use rover_base::stdext::MultiMap;
use rover_base::user_data::Key;
use rover_core::import::ImportCandidate;
use rover_core::lang_core::DbPsiPattern;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::psi::ext::AnyRsMethodOrField;
use rover_core::resolve::ref_::{AnyDotExprResolveVariant, MethodResolveVariant};
use rover_core::resolve::{AnyScopeEntry, ImplLookup, RsResolveProcessor, RsResolveProcessorBase};
use rover_core::types::ExtensionsRsElementExt;
use rover_core::types::Substitution;
use rover_core::types::infer::ExpectedType;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsEnumItem, RsPath};
use rover_syntax::pattern::ProcessingContext;
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::completion::lookup_elements::CompletionScopeEntry;
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertionContext, LookupElement,
};

/// Completes the references at the caret: paths, methods and fields, labels, lifetimes, etc.,
/// including the items that are not in scope yet (with an auto-import on insertion).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsCommonCompletionProvider;

impl CompletionProvider for RsCommonCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        todo!()
    }
}

impl RsCompletionProvider for RsCommonCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        todo!()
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
        todo!()
    }

    fn process_path_variants(
        db: &RoverDb,
        element: &PsiNode<RsPath>,
        processor: &mut RsResolveProcessor<'_>,
    ) {
        todo!()
    }

    fn process_unresolved_imports(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
        result: &mut CompletionResultSet,
        context: &RsCompletionContext<'_>,
    ) {
        todo!()
    }

    pub fn add_method_and_field_completion(
        db: &RoverDb,
        element: &AnyRsMethodOrField,
        result: &mut CompletionResultSet,
        context: &RsCompletionContext<'_>,
    ) {
        todo!()
    }

    fn add_method_and_field_completion_impl_rs_method_or_field(
        db: &RoverDb,
        element: &AnyRsMethodOrField,
        processor: &mut dyn RsResolveProcessorBase<AnyDotExprResolveVariant>,
    ) {
        todo!()
    }

    fn add_method_and_field_completion_impl_ty(
        db: &RoverDb,
        receiver_ty: &Ty,
        element: &AnyRsMethodOrField,
        lookup: &ImplLookup<'_>,
        processor: &mut dyn RsResolveProcessorBase<AnyDotExprResolveVariant>,
    ) {
        todo!()
    }

    /// Adds `.iter().method()` variants for the methods of the iterator returned by `.iter()`.
    fn add_iterator_methods(
        db: &RoverDb,
        element: &AnyRsMethodOrField,
        iter_method_return_type: &Ty,
        context: &RsCompletionContext<'_>,
        original_processor: &mut MethodsAndFieldsCompletionProcessor<'_, '_>,
    ) {
        todo!()
    }

    fn add_completions_for_out_of_scope_items(
        db: &RoverDb,
        position: &SyntaxToken,
        path: &PsiNode<RsPath>,
        result: &mut CompletionResultSet,
        processed_path_elements: &MultiMap<SmolStr, AnyRsElement>,
        expected_ty: Option<&ExpectedType>,
    ) {
        todo!()
    }

    /// Adds completions for the case `HashMap::/*caret*/` where `HashMap` is not imported.
    fn add_completions_for_out_of_scope_first_path_segment(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
        result: &mut CompletionResultSet,
        context: &RsCompletionContext<'_>,
    ) {
        todo!()
    }

    fn create_lookup_element_with_import_candidate(
        db: &RoverDb,
        scope_entry: CompletionScopeEntry,
        context: &RsCompletionContext<'_>,
        candidate: &ImportCandidate,
    ) -> LookupElement {
        todo!()
    }

    fn is_in_same_rust_mod(db: &RoverDb, element1: &SyntaxElement, element2: &SyntaxElement) -> bool {
        todo!()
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
        todo!()
    }

    /// The return type of the single `.iter()` method that doesn't require importing a trait,
    /// if it implements `Iterator`.
    fn get_return_type(&self, db: &RoverDb, context: &RsCompletionContext<'_>) -> Option<Ty> {
        todo!()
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

/// Ignores the items that are not ancestor modules of `path` in path completion inside a
/// visibility restriction: `pub(in <here>)`.
fn filter_vis_restriction_paths<'a>(
    db: &'a RoverDb,
    path: &PsiNode<RsPath>,
    processor: Box<RsResolveProcessor<'a>>,
) -> Box<RsResolveProcessor<'a>> {
    todo!()
}

/// Ignores the items that are not traits (or modules, which could lead to traits) inside trait
/// refs: `impl /*here*/ for <type>`, `fn foo<T: /*here*/>() {}`.
fn filter_trait_ref_paths<'a>(
    db: &'a RoverDb,
    path: &PsiNode<RsPath>,
    processor: Box<RsResolveProcessor<'a>>,
) -> Box<RsResolveProcessor<'a>> {
    todo!()
}

fn filter_assoc_types<'a>(
    db: &'a RoverDb,
    path: &PsiNode<RsPath>,
    processor: Box<RsResolveProcessor<'a>>,
) -> Box<RsResolveProcessor<'a>> {
    todo!()
}

/// Filters the associated items by the trait bounds of their impls, evaluated for the receiver
/// type.
fn filter_path_completion_variants_by_trait_bounds<'a>(
    processor: Box<RsResolveProcessor<'a>>,
    lookup: &ImplLookup<'a>,
) -> Box<RsResolveProcessor<'a>> {
    todo!()
}

fn filter_method_completion_variants_by_trait_bounds<'a>(
    lookup: &ImplLookup<'a>,
    receiver: &Ty,
    processor: Box<dyn RsResolveProcessorBase<AnyDotExprResolveVariant> + 'a>,
) -> Box<dyn RsResolveProcessorBase<AnyDotExprResolveVariant> + 'a> {
    todo!()
}

/// There can be multiple impls of the same trait on different dereference levels. For example,
/// `Debug` is implemented for `str` and for `&str`, so the completion variants for both impls
/// are received, but they are identical for a user.
///
/// Deduplicates method completion variants by the method name and the trait. Should be applied
/// after [`filter_method_completion_variants_by_trait_bounds`].
fn deduplicate_method_completion_variants<'a>(
    processor: Box<dyn RsResolveProcessorBase<AnyDotExprResolveVariant> + 'a>,
) -> Box<dyn RsResolveProcessorBase<AnyDotExprResolveVariant> + 'a> {
    todo!()
}

struct MethodsAndFieldsCompletionProcessor<'a, 'db> {
    db: &'db RoverDb,
    method_or_field: AnyRsMethodOrField,
    result: &'a mut CompletionResultSet,
    context: &'a RsCompletionContext<'db>,
}

impl RsResolveProcessorBase<AnyDotExprResolveVariant> for MethodsAndFieldsCompletionProcessor<'_, '_> {
    fn process(&mut self, entry: AnyDotExprResolveVariant) -> bool {
        todo!()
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
    todo!()
}

fn add_processed_path_name<'a>(
    processor: &'a mut RsResolveProcessor<'_>,
    processed_path_elements: &'a mut MultiMap<SmolStr, AnyRsElement>,
) -> Box<RsResolveProcessor<'a>> {
    todo!()
}

fn get_expected_type_for_enclosing_path_or_dot_expr(
    db: &RoverDb,
    element: &AnyRsElement,
) -> Option<ExpectedType> {
    todo!()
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
    todo!()
}

pub trait RsCommonCompletionProviderInsertionContextExt {
    /// Imports `candidate` if out-of-scope items are imported on completion.
    fn import(&mut self, candidate: &ImportCandidate);
}

impl RsCommonCompletionProviderInsertionContextExt for InsertionContext<'_> {
    fn import(&mut self, candidate: &ImportCandidate) {
        todo!()
    }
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
    db: &'db RoverDb,
    result: &'a mut CompletionResultSet,
    context: &'a RsCompletionContext<'db>,
}

impl RsResolveProcessorBase<AnyScopeEntry> for CompletionVariantsCollector<'_, '_> {
    fn process(&mut self, entry: AnyScopeEntry) -> bool {
        todo!()
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        None
    }
}

impl CompletionVariantsCollector<'_, '_> {
    fn add_enum_variants_if_needed(&mut self, entry: &AnyScopeEntry) {
        todo!()
    }

    fn add_associated_items_if_needed(&mut self, entry: &AnyScopeEntry) {
        todo!()
    }
}
