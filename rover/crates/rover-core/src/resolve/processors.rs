//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/Processors.kt

use rover_cargo::project::workspace::PackageOrigin;
use rover_cargo::toolchain::RustChannel;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsEnumVariant, RsFunction, RsPath, RsUseItem};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::psi::RsStability;
use crate::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode,
    RsElement,
};
use crate::psi::ext::{
    AnyRsAbstractable, AnyRsDocAndAttributeOwner, AnyRsFieldDecl, AnyRsOuterAttributeOwner,
    RsAbstractableExt, RsAbstractableOwner, RsDocAndAttributeOwnerExt, RsElementExt, RsFunctionExt,
    RsNamedElement, RsReferenceElementBase, RsVisibilityRsVisibleExt,
};
use crate::psi::rs_file::RsFileBase;
use crate::resolve::impl_lookup::TraitImplSource;
use crate::resolve::path_resolution_context::PathResolutionContext;
use crate::resolve::ref_::MethodResolveVariant;
use crate::resolve::rs_path_resolve_result::RsPathResolveResult;
use crate::resolve::scope_entry::{
    Namespaces, ScopeEntry, ScopeEntryWithVisibility, SimpleScopeEntry, VisibilityFilter,
    VisibilityStatus,
};
use crate::types::infer::FoldExt;
use crate::types::substitution::Substitution;
use crate::types::ty::{Ty, TyInfer, TyKind, TypeFoldable, TypeFolder};

/// A callback over `T` values; returns `true` to stop the processing.
pub type RsProcessor<'a, T> = dyn FnMut(T) -> bool + 'a;

/// Consumes the [`ScopeEntry`]s visible at some location, see `name_resolution`.
pub trait RsResolveProcessorBase<T: ScopeEntry> {
    /// Returns `true` to stop further processing, `false` to continue the search.
    fn process(&mut self, entry: T) -> bool;

    /// The names of the entries the processor is interested in, if it is interested only in
    /// some names (improves performance of resolve2). `None` in completion.
    fn names(&self) -> Option<&FxHashSet<SmolStr>>;

    fn accepts_name(&self, name: &str) -> bool {
        self.names().is_none_or(|names| names.contains(name))
    }
}

pub type RsResolveProcessor<'a> = dyn RsResolveProcessorBase<AnyScopeEntry> + 'a;

pub type RsMethodResolveProcessor<'a> = dyn RsResolveProcessorBase<MethodResolveVariant> + 'a;

/// Any of the scope entries produced by name resolution.
#[derive(Debug, Clone)]
pub enum AnyScopeEntry {
    Simple(SimpleScopeEntry),
    WithVisibility(ScopeEntryWithVisibility),
    AssocItem(AssocItemScopeEntry),
}

impl ScopeEntry for AnyScopeEntry {
    fn name(&self) -> &str {
        match self {
            AnyScopeEntry::Simple(it) => it.name(),
            AnyScopeEntry::WithVisibility(it) => it.name(),
            AnyScopeEntry::AssocItem(it) => it.name(),
        }
    }

    fn element(&self) -> AnyRsElement {
        match self {
            AnyScopeEntry::Simple(it) => it.element(),
            AnyScopeEntry::WithVisibility(it) => it.element(),
            AnyScopeEntry::AssocItem(it) => it.element(),
        }
    }

    fn namespaces(&self) -> Namespaces {
        match self {
            AnyScopeEntry::Simple(it) => it.namespaces(),
            AnyScopeEntry::WithVisibility(it) => it.namespaces(),
            AnyScopeEntry::AssocItem(it) => it.namespaces(),
        }
    }

    fn subst(&self) -> &Substitution {
        match self {
            AnyScopeEntry::Simple(it) => it.subst(),
            AnyScopeEntry::WithVisibility(it) => it.subst(),
            AnyScopeEntry::AssocItem(it) => it.subst(),
        }
    }

    fn do_copy_with_ns(&self, namespaces: Namespaces) -> AnyScopeEntry {
        match self {
            AnyScopeEntry::Simple(it) => AnyScopeEntry::Simple(it.do_copy_with_ns(namespaces)),
            AnyScopeEntry::WithVisibility(it) => {
                AnyScopeEntry::WithVisibility(it.do_copy_with_ns(namespaces))
            }
            AnyScopeEntry::AssocItem(it) => {
                AnyScopeEntry::AssocItem(it.do_copy_with_ns(namespaces))
            }
        }
    }

    fn get_visibility_status_from(&self, db: &RoverDb, context: &AnyRsElement) -> VisibilityStatus {
        match self {
            AnyScopeEntry::Simple(it) => it.get_visibility_status_from(db, context),
            AnyScopeEntry::WithVisibility(it) => it.get_visibility_status_from(db, context),
            AnyScopeEntry::AssocItem(it) => it.get_visibility_status_from(db, context),
        }
    }
}

impl From<SimpleScopeEntry> for AnyScopeEntry {
    fn from(entry: SimpleScopeEntry) -> AnyScopeEntry {
        AnyScopeEntry::Simple(entry)
    }
}

impl From<ScopeEntryWithVisibility> for AnyScopeEntry {
    fn from(entry: ScopeEntryWithVisibility) -> AnyScopeEntry {
        AnyScopeEntry::WithVisibility(entry)
    }
}

impl From<AssocItemScopeEntry> for AnyScopeEntry {
    fn from(entry: AssocItemScopeEntry) -> AnyScopeEntry {
        AnyScopeEntry::AssocItem(entry)
    }
}

/// A scope entry of an associated item (a function, a constant or a type alias of a trait or
/// an impl).
pub trait AssocItemScopeEntryBase: ScopeEntry {
    fn self_ty(&self) -> &Ty;

    fn source(&self) -> &TraitImplSource;
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AssocItemScopeEntry {
    pub name: SmolStr,
    pub element: AnyRsAbstractable,
    pub namespaces: Namespaces,
    pub subst: Substitution,
    pub self_ty: Ty,
    pub source: TraitImplSource,
}

impl AssocItemScopeEntry {
    pub fn new(
        name: SmolStr,
        element: AnyRsAbstractable,
        namespaces: Namespaces,
        subst: Substitution,
        self_ty: Ty,
        source: TraitImplSource,
    ) -> AssocItemScopeEntry {
        AssocItemScopeEntry {
            name,
            element,
            namespaces,
            subst,
            self_ty,
            source,
        }
    }
}

impl ScopeEntry for AssocItemScopeEntry {
    fn name(&self) -> &str {
        &self.name
    }

    fn element(&self) -> AnyRsElement {
        AnyRsElement::from_psi_node(self.element.psi())
            .expect("invariant: associated items are Rust elements")
    }

    fn namespaces(&self) -> Namespaces {
        self.namespaces
    }

    fn subst(&self) -> &Substitution {
        &self.subst
    }

    fn do_copy_with_ns(&self, namespaces: Namespaces) -> AssocItemScopeEntry {
        AssocItemScopeEntry {
            namespaces,
            ..self.clone()
        }
    }
}

impl AssocItemScopeEntryBase for AssocItemScopeEntry {
    fn self_ty(&self) -> &Ty {
        &self.self_ty
    }

    fn source(&self) -> &TraitImplSource {
        &self.source
    }
}

struct ClosureProcessor<F> {
    processor: F,
}

impl<F: FnMut(AnyScopeEntry) -> bool> RsResolveProcessorBase<AnyScopeEntry>
    for ClosureProcessor<F>
{
    fn process(&mut self, entry: AnyScopeEntry) -> bool {
        (self.processor)(entry)
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        None
    }
}

/// A processor accepting all names that stops once `processor` returns `true`.
pub fn create_stoppable_processor(
    processor: impl FnMut(AnyScopeEntry) -> bool,
) -> impl RsResolveProcessorBase<AnyScopeEntry> {
    ClosureProcessor { processor }
}

/// A processor accepting all names that never stops.
pub fn create_processor(
    mut processor: impl FnMut(AnyScopeEntry),
) -> impl RsResolveProcessorBase<AnyScopeEntry> {
    create_stoppable_processor(move |entry| {
        processor(entry);
        false
    })
}

pub trait ProcessorsRsResolveProcessorBaseExt<T: ScopeEntry>: RsResolveProcessorBase<T> {
    fn wrap_with_mapper<U, F>(&mut self, mapper: F) -> MappingProcessor<'_, Self, F>
    where
        U: ScopeEntry,
        F: FnMut(U) -> T;

    fn wrap_with_non_null_mapper<U, F>(
        &mut self,
        mapper: F,
    ) -> NonNullMappingProcessor<'_, Self, F>
    where
        U: ScopeEntry,
        F: FnMut(U) -> Option<T>;

    fn wrap_with_filter<F>(&mut self, filter: F) -> FilteringProcessor<'_, Self, F>
    where
        F: FnMut(&T) -> bool;

    fn wrap_with_before_processing_handler<F>(
        &mut self,
        handler: F,
    ) -> BeforeProcessingProcessor<'_, Self, F>
    where
        F: FnMut(&T);

    fn wrap_with_shadowing_processor<'a>(
        &'a mut self,
        prev_scope: &'a FxHashMap<SmolStr, Namespaces>,
        ns: Namespaces,
    ) -> ShadowingProcessor<'a, Self>;

    fn wrap_with_shadowing_processor_and_update_scope<'a>(
        &'a mut self,
        prev_scope: &'a FxHashMap<SmolStr, Namespaces>,
        curr_scope: &'a mut FxHashMap<SmolStr, Namespaces>,
        ns: Namespaces,
    ) -> ShadowingAndUpdateScopeProcessor<'a, Self>;

    fn wrap_with_shadowing_processor_and_immediately_update_scope<'a>(
        &'a mut self,
        prev_scope: &'a mut FxHashMap<SmolStr, Namespaces>,
        ns: Namespaces,
    ) -> ShadowingAndImmediatelyUpdateScopeProcessor<'a, Self>;
}

impl<T: ScopeEntry, P: RsResolveProcessorBase<T> + ?Sized> ProcessorsRsResolveProcessorBaseExt<T>
    for P
{
    fn wrap_with_mapper<U, F>(&mut self, mapper: F) -> MappingProcessor<'_, P, F>
    where
        U: ScopeEntry,
        F: FnMut(U) -> T,
    {
        MappingProcessor {
            original: self,
            mapper,
        }
    }

    fn wrap_with_non_null_mapper<U, F>(&mut self, mapper: F) -> NonNullMappingProcessor<'_, P, F>
    where
        U: ScopeEntry,
        F: FnMut(U) -> Option<T>,
    {
        NonNullMappingProcessor {
            original: self,
            mapper,
        }
    }

    fn wrap_with_filter<F>(&mut self, filter: F) -> FilteringProcessor<'_, P, F>
    where
        F: FnMut(&T) -> bool,
    {
        FilteringProcessor {
            original: self,
            filter,
        }
    }

    fn wrap_with_before_processing_handler<F>(
        &mut self,
        handler: F,
    ) -> BeforeProcessingProcessor<'_, P, F>
    where
        F: FnMut(&T),
    {
        BeforeProcessingProcessor {
            original: self,
            handler,
        }
    }

    fn wrap_with_shadowing_processor<'a>(
        &'a mut self,
        prev_scope: &'a FxHashMap<SmolStr, Namespaces>,
        ns: Namespaces,
    ) -> ShadowingProcessor<'a, P> {
        ShadowingProcessor {
            original: self,
            prev_scope,
            ns,
        }
    }

    fn wrap_with_shadowing_processor_and_update_scope<'a>(
        &'a mut self,
        prev_scope: &'a FxHashMap<SmolStr, Namespaces>,
        curr_scope: &'a mut FxHashMap<SmolStr, Namespaces>,
        ns: Namespaces,
    ) -> ShadowingAndUpdateScopeProcessor<'a, P> {
        ShadowingAndUpdateScopeProcessor {
            original: self,
            prev_scope,
            curr_scope,
            ns,
        }
    }

    fn wrap_with_shadowing_processor_and_immediately_update_scope<'a>(
        &'a mut self,
        prev_scope: &'a mut FxHashMap<SmolStr, Namespaces>,
        ns: Namespaces,
    ) -> ShadowingAndImmediatelyUpdateScopeProcessor<'a, P> {
        ShadowingAndImmediatelyUpdateScopeProcessor {
            original: self,
            prev_scope,
            ns,
        }
    }
}

/// Maps entries with `mapper` before passing them to the original processor.
pub struct MappingProcessor<'a, P: ?Sized, F> {
    original: &'a mut P,
    mapper: F,
}

impl<T, U, P, F> RsResolveProcessorBase<U> for MappingProcessor<'_, P, F>
where
    T: ScopeEntry,
    U: ScopeEntry,
    P: RsResolveProcessorBase<T> + ?Sized,
    F: FnMut(U) -> T,
{
    fn process(&mut self, entry: U) -> bool {
        let mapped = (self.mapper)(entry);
        self.original.process(mapped)
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        self.original.names()
    }
}

/// Maps entries with `mapper` and skips the entries it maps to `None`.
pub struct NonNullMappingProcessor<'a, P: ?Sized, F> {
    original: &'a mut P,
    mapper: F,
}

impl<T, U, P, F> RsResolveProcessorBase<U> for NonNullMappingProcessor<'_, P, F>
where
    T: ScopeEntry,
    U: ScopeEntry,
    P: RsResolveProcessorBase<T> + ?Sized,
    F: FnMut(U) -> Option<T>,
{
    fn process(&mut self, entry: U) -> bool {
        match (self.mapper)(entry) {
            Some(mapped) => self.original.process(mapped),
            None => false,
        }
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        self.original.names()
    }
}

/// Passes only the entries accepted by `filter` to the original processor.
pub struct FilteringProcessor<'a, P: ?Sized, F> {
    original: &'a mut P,
    filter: F,
}

impl<T, P, F> RsResolveProcessorBase<T> for FilteringProcessor<'_, P, F>
where
    T: ScopeEntry,
    P: RsResolveProcessorBase<T> + ?Sized,
    F: FnMut(&T) -> bool,
{
    fn process(&mut self, entry: T) -> bool {
        (self.filter)(&entry) && self.original.process(entry)
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        self.original.names()
    }
}

/// Calls `handler` on every entry before passing it to the original processor.
pub struct BeforeProcessingProcessor<'a, P: ?Sized, F> {
    original: &'a mut P,
    handler: F,
}

impl<T, P, F> RsResolveProcessorBase<T> for BeforeProcessingProcessor<'_, P, F>
where
    T: ScopeEntry,
    P: RsResolveProcessorBase<T> + ?Sized,
    F: FnMut(&T),
{
    fn process(&mut self, entry: T) -> bool {
        (self.handler)(&entry);
        self.original.process(entry)
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        self.original.names()
    }
}

/// Hides the namespaces of an entry that are already occupied by a same-named entry of
/// `prev_scope`.
pub struct ShadowingProcessor<'a, P: ?Sized> {
    original: &'a mut P,
    prev_scope: &'a FxHashMap<SmolStr, Namespaces>,
    ns: Namespaces,
}

impl<T, P> RsResolveProcessorBase<T> for ShadowingProcessor<'_, P>
where
    T: ScopeEntry,
    P: RsResolveProcessorBase<T> + ?Sized,
{
    fn process(&mut self, entry: T) -> bool {
        let prev_ns = match entry.name() {
            "_" => None,
            name => self.prev_scope.get(name).copied(),
        };
        let Some(prev_ns) = prev_ns else {
            return self.original.process(entry);
        };
        let rest_ns = entry.namespaces().difference(prev_ns);
        self.ns.intersects(rest_ns) && self.original.process(entry.do_copy_with_ns(rest_ns))
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        self.original.names()
    }
}

/// Like [`ShadowingProcessor`], but also records the namespaces of the processed entries in
/// `curr_scope`.
pub struct ShadowingAndUpdateScopeProcessor<'a, P: ?Sized> {
    original: &'a mut P,
    prev_scope: &'a FxHashMap<SmolStr, Namespaces>,
    curr_scope: &'a mut FxHashMap<SmolStr, Namespaces>,
    ns: Namespaces,
}

impl<T, P> RsResolveProcessorBase<T> for ShadowingAndUpdateScopeProcessor<'_, P>
where
    T: ScopeEntry,
    P: RsResolveProcessorBase<T> + ?Sized,
{
    fn process(&mut self, entry: T) -> bool {
        let name = entry.name();
        if !self.original.accepts_name(name) || name == "_" {
            return self.original.process(entry);
        }
        let name = SmolStr::new(name);
        let prev_ns = self.prev_scope.get(&name).copied();
        let new_ns = entry.namespaces();
        let entry = match prev_ns {
            Some(prev_ns) => {
                let rest_ns = new_ns.difference(prev_ns);
                if !self.ns.intersects(rest_ns) {
                    return false;
                }
                entry.do_copy_with_ns(rest_ns)
            }
            None => entry,
        };
        self.curr_scope
            .insert(name, prev_ns.map_or(new_ns, |prev_ns| prev_ns | new_ns));
        self.original.process(entry)
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        self.original.names()
    }
}

/// Skips the entries whose names are already in `prev_scope` and records the names of the
/// processed entries there immediately.
pub struct ShadowingAndImmediatelyUpdateScopeProcessor<'a, P: ?Sized> {
    original: &'a mut P,
    prev_scope: &'a mut FxHashMap<SmolStr, Namespaces>,
    ns: Namespaces,
}

impl<T, P> RsResolveProcessorBase<T> for ShadowingAndImmediatelyUpdateScopeProcessor<'_, P>
where
    T: ScopeEntry,
    P: RsResolveProcessorBase<T> + ?Sized,
{
    fn process(&mut self, entry: T) -> bool {
        if self.prev_scope.contains_key(entry.name()) {
            return false;
        }
        let name = SmolStr::new(entry.name());
        let result = self.original.process(entry);
        if self.original.accepts_name(&name) {
            self.prev_scope.insert(name, self.ns);
        }
        result
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        self.original.names()
    }
}

/// Collects the resolve results of `path` from the entries passed by `f` to the processor.
pub fn collect_path_resolve_variants(
    db: &RoverDb,
    ctx: &PathResolutionContext<'_>,
    path: &PsiNode<RsPath>,
    f: impl FnOnce(&mut RsResolveProcessor<'_>) -> bool,
) -> Vec<RsPathResolveResult<AnyRsElement>> {
    let Some(reference_name) = path.reference_name(db) else {
        return Vec::new();
    };
    let mut processor = SinglePathResolveVariantsCollector {
        db,
        ctx,
        names: FxHashSet::from_iter([reference_name.clone()]),
        reference_name,
        result: Vec::new(),
    };
    f(&mut processor);
    processor.result
}

struct SinglePathResolveVariantsCollector<'a, 'db> {
    db: &'a RoverDb,
    ctx: &'a PathResolutionContext<'db>,
    reference_name: SmolStr,
    names: FxHashSet<SmolStr>,
    result: Vec<RsPathResolveResult<AnyRsElement>>,
}

impl RsResolveProcessorBase<AnyScopeEntry> for SinglePathResolveVariantsCollector<'_, '_> {
    fn process(&mut self, entry: AnyScopeEntry) -> bool {
        if entry.name() == self.reference_name {
            collect_path_scope_entry(self.db, self.ctx, &mut self.result, &entry);
        }
        false
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        Some(&self.names)
    }
}

/// Like [`collect_path_resolve_variants`], but resolves several paths at once.
pub fn collect_multiple_path_resolve_variants(
    db: &RoverDb,
    ctx: &PathResolutionContext<'_>,
    paths: &[PsiNode<RsPath>],
    f: impl FnOnce(&mut RsResolveProcessor<'_>) -> bool,
) -> FxHashMap<PsiNode<RsPath>, Vec<RsPathResolveResult<AnyRsElement>>> {
    let mut name_by_path = Vec::with_capacity(paths.len());
    let mut result_by_name = FxHashMap::default();
    for path in paths {
        let Some(name) = path.reference_name(db) else {
            continue;
        };
        result_by_name.entry(name.clone()).or_insert_with(Vec::new);
        name_by_path.push((path.clone(), name));
    }
    let mut processor = MultiplePathsResolveVariantsCollector {
        db,
        ctx,
        names: result_by_name.keys().cloned().collect(),
        result_by_name,
    };
    f(&mut processor);
    let result_by_name = processor.result_by_name;
    name_by_path
        .into_iter()
        .map(|(path, name)| {
            let list = result_by_name.get(&name).cloned().unwrap_or_default();
            (path, list)
        })
        .collect()
}

struct MultiplePathsResolveVariantsCollector<'a, 'db> {
    db: &'a RoverDb,
    ctx: &'a PathResolutionContext<'db>,
    names: FxHashSet<SmolStr>,
    result_by_name: FxHashMap<SmolStr, Vec<RsPathResolveResult<AnyRsElement>>>,
}

impl RsResolveProcessorBase<AnyScopeEntry> for MultiplePathsResolveVariantsCollector<'_, '_> {
    fn process(&mut self, entry: AnyScopeEntry) -> bool {
        if let Some(list) = self.result_by_name.get_mut(entry.name()) {
            collect_path_scope_entry(self.db, self.ctx, list, &entry);
        }
        false
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        Some(&self.names)
    }
}

fn collect_path_scope_entry(
    db: &RoverDb,
    ctx: &PathResolutionContext<'_>,
    result: &mut Vec<RsPathResolveResult<AnyRsElement>>,
    e: &AnyScopeEntry,
) {
    let element = e.element();
    if !exists_after_expansion(db, &element) {
        return;
    }
    let visibility_status = e.get_visibility_status_from(db, &ctx.context);
    if visibility_status == VisibilityStatus::CfgDisabled {
        return;
    }
    let is_visible = visibility_status == VisibilityStatus::Visible;
    result.push(RsPathResolveResult::new(
        element,
        fold_ty_infer_with_ty_placeholder(e.subst()),
        is_visible,
        e.namespaces(),
    ));
}

/// Whether the element is not a [`RsDocAndAttributeOwner`](crate::psi::ext::RsDocAndAttributeOwner)
/// or exists after cfg and attribute macro expansion.
fn exists_after_expansion(db: &RoverDb, element: &AnyRsElement) -> bool {
    element
        .cast::<AnyRsDocAndAttributeOwner>()
        .is_none_or(|owner| owner.exists_after_expansion_self(db))
}

/// Replaces the type variables incorrectly created during name resolution with
/// `TyPlaceholder` (for `_` types) or `TyUnknown`.
fn fold_ty_infer_with_ty_placeholder(subst: &Substitution) -> Substitution {
    subst.fold_with(&mut TyInferToTyPlaceholderFolder)
}

struct TyInferToTyPlaceholderFolder;

impl TypeFolder for TyInferToTyPlaceholderFolder {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        let folded_ty = match ty.kind() {
            TyKind::Infer(TyInfer::TyVar(var)) => match &var.origin {
                Some(origin) if matches!(origin.kind(), TyKind::Placeholder(_)) => origin.clone(),
                _ => Ty::unknown(),
            },
            _ => ty,
        };
        if folded_ty.has_ty_infer() {
            folded_ty.super_fold_with(self)
        } else {
            folded_ty
        }
    }
}

/// The elements of the entries named `reference_name` that exist after cfg expansion.
pub fn collect_resolve_variants(
    db: &RoverDb,
    reference_name: Option<&str>,
    f: impl FnOnce(&mut RsResolveProcessor<'_>) -> bool,
) -> Vec<AnyRsElement> {
    let Some(reference_name) = reference_name else {
        return Vec::new();
    };
    let reference_name = SmolStr::new(reference_name);
    let mut processor = ResolveVariantsCollector {
        db,
        names: FxHashSet::from_iter([reference_name.clone()]),
        reference_name,
        result: Vec::new(),
    };
    f(&mut processor);
    processor.result
}

struct ResolveVariantsCollector<'a> {
    db: &'a RoverDb,
    reference_name: SmolStr,
    names: FxHashSet<SmolStr>,
    result: Vec<AnyRsElement>,
}

impl RsResolveProcessorBase<AnyScopeEntry> for ResolveVariantsCollector<'_> {
    fn process(&mut self, entry: AnyScopeEntry) -> bool {
        if entry.name() == self.reference_name {
            let element = entry.element();
            if exists_after_expansion(self.db, &element) {
                self.result.push(element);
            }
        }
        false
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        Some(&self.names)
    }
}

/// The entries named `reference_name` whose elements exist after cfg expansion.
pub fn collect_resolve_variants_as_scope_entries<T: ScopeEntry>(
    db: &RoverDb,
    reference_name: Option<&str>,
    f: impl FnOnce(&mut dyn RsResolveProcessorBase<T>) -> bool,
) -> Vec<T> {
    let Some(reference_name) = reference_name else {
        return Vec::new();
    };
    let reference_name = SmolStr::new(reference_name);
    let mut processor = ResolveVariantsAsScopeEntriesCollector {
        db,
        names: FxHashSet::from_iter([reference_name.clone()]),
        reference_name,
        result: Vec::new(),
    };
    f(&mut processor);
    processor.result
}

struct ResolveVariantsAsScopeEntriesCollector<'a, T> {
    db: &'a RoverDb,
    reference_name: SmolStr,
    names: FxHashSet<SmolStr>,
    result: Vec<T>,
}

impl<T: ScopeEntry> RsResolveProcessorBase<T> for ResolveVariantsAsScopeEntriesCollector<'_, T> {
    fn process(&mut self, entry: T) -> bool {
        if entry.name() == self.reference_name && exists_after_expansion(self.db, &entry.element())
        {
            self.result.push(entry);
        }
        false
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        Some(&self.names)
    }
}

pub fn pick_first_resolve_variant(
    db: &RoverDb,
    reference_name: Option<&str>,
    f: impl FnOnce(&mut RsResolveProcessor<'_>) -> bool,
) -> Option<AnyRsElement> {
    pick_first_resolve_entry(db, reference_name, f).map(|entry| entry.element())
}

/// The first entry named `reference_name` whose element exists after cfg expansion.
pub fn pick_first_resolve_entry(
    db: &RoverDb,
    reference_name: Option<&str>,
    f: impl FnOnce(&mut RsResolveProcessor<'_>) -> bool,
) -> Option<AnyScopeEntry> {
    let reference_name = SmolStr::new(reference_name?);
    let mut processor = PickFirstScopeEntryCollector {
        db,
        names: FxHashSet::from_iter([reference_name.clone()]),
        reference_name,
        result: None,
    };
    f(&mut processor);
    processor.result
}

struct PickFirstScopeEntryCollector<'a> {
    db: &'a RoverDb,
    reference_name: SmolStr,
    names: FxHashSet<SmolStr>,
    result: Option<AnyScopeEntry>,
}

impl RsResolveProcessorBase<AnyScopeEntry> for PickFirstScopeEntryCollector<'_> {
    fn process(&mut self, entry: AnyScopeEntry) -> bool {
        if entry.name() == self.reference_name && exists_after_expansion(self.db, &entry.element())
        {
            self.result = Some(entry);
            return true;
        }
        false
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        Some(&self.names)
    }
}

/// The names of all entries except `_`.
pub fn collect_names(f: impl FnOnce(&mut RsResolveProcessor<'_>) -> bool) -> FxHashSet<SmolStr> {
    let mut processor = NamesCollector::default();
    f(&mut processor);
    processor.result
}

#[derive(Default)]
struct NamesCollector {
    result: FxHashSet<SmolStr>,
}

impl RsResolveProcessorBase<AnyScopeEntry> for NamesCollector {
    fn process(&mut self, entry: AnyScopeEntry) -> bool {
        if entry.name() != "_" {
            self.result.insert(SmolStr::new(entry.name()));
        }
        false
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        None
    }
}

pub trait ProcessorsRsResolveProcessorExt: RsResolveProcessorBase<AnyScopeEntry> {
    /// Processes a [`SimpleScopeEntry`].
    fn process_simple(
        &mut self,
        name: &str,
        namespaces: Namespaces,
        e: impl Into<AnyRsElement>,
    ) -> bool;

    /// Processes a [`ScopeEntryWithVisibility`].
    fn process_with_visibility(
        &mut self,
        name: &str,
        e: impl Into<AnyRsElement>,
        namespaces: Namespaces,
        visibility_filter: VisibilityFilter,
    ) -> bool;

    /// Processes the element named `name` computed by `e`, if the processor accepts `name`.
    fn lazy(
        &mut self,
        name: &str,
        namespaces: Namespaces,
        e: impl FnOnce() -> Option<AnyRsElement>,
    ) -> bool;

    /// Processes `e` under its own name, if it has one.
    fn process_named_element(
        &mut self,
        db: &RoverDb,
        e: &AnyRsNamedElement,
        namespaces: Namespaces,
    ) -> bool;

    fn process_all(
        &mut self,
        db: &RoverDb,
        elements: &[AnyRsNamedElement],
        namespaces: Namespaces,
    ) -> bool;
}

impl<P: RsResolveProcessorBase<AnyScopeEntry> + ?Sized> ProcessorsRsResolveProcessorExt for P {
    fn process_simple(
        &mut self,
        name: &str,
        namespaces: Namespaces,
        e: impl Into<AnyRsElement>,
    ) -> bool {
        self.process(SimpleScopeEntry::new(SmolStr::new(name), e.into(), namespaces).into())
    }

    fn process_with_visibility(
        &mut self,
        name: &str,
        e: impl Into<AnyRsElement>,
        namespaces: Namespaces,
        visibility_filter: VisibilityFilter,
    ) -> bool {
        let entry = ScopeEntryWithVisibility::new(
            SmolStr::new(name),
            e.into(),
            namespaces,
            visibility_filter,
        );
        self.process(entry.into())
    }

    fn lazy(
        &mut self,
        name: &str,
        namespaces: Namespaces,
        e: impl FnOnce() -> Option<AnyRsElement>,
    ) -> bool {
        if !self.accepts_name(name) {
            return false;
        }
        let Some(element) = e() else {
            return false;
        };
        self.process_simple(name, namespaces, element)
    }

    fn process_named_element(
        &mut self,
        db: &RoverDb,
        e: &AnyRsNamedElement,
        namespaces: Namespaces,
    ) -> bool {
        let Some(name) = e.name(db) else {
            return false;
        };
        self.process_simple(&name, namespaces, e.clone())
    }

    fn process_all(
        &mut self,
        db: &RoverDb,
        elements: &[AnyRsNamedElement],
        namespaces: Namespaces,
    ) -> bool {
        elements
            .iter()
            .any(|it| self.process_named_element(db, it, namespaces))
    }
}

pub fn process_all_scope_entries(
    elements: &[AnyScopeEntry],
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    elements.iter().any(|it| processor.process(it.clone()))
}

pub fn process_all_with_subst(
    db: &RoverDb,
    elements: &[AnyRsNamedElement],
    subst: &Substitution,
    namespaces: Namespaces,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    for e in elements {
        let Some(name) = e.name(db) else {
            continue;
        };
        let entry = SimpleScopeEntry {
            name,
            element: e.clone().into(),
            namespaces,
            subst: subst.clone(),
        };
        if processor.process(entry.into()) {
            return true;
        }
    }
    false
}

/// Skips test functions and the elements that are disabled by `#[cfg]`.
pub fn filter_not_cfg_disabled_items_and_test_functions<'a>(
    db: &'a RoverDb,
    processor: &'a mut RsResolveProcessor<'_>,
) -> impl RsResolveProcessorBase<AnyScopeEntry> + 'a {
    processor.wrap_with_filter(move |e| is_not_cfg_disabled_item_or_test_function(db, e))
}

fn is_not_cfg_disabled_item_or_test_function(db: &RoverDb, e: &AnyScopeEntry) -> bool {
    let element = e.element();
    if element
        .cast::<PsiNode<RsFunction>>()
        .is_some_and(|function| function.is_test(db))
    {
        return false;
    }
    exists_after_expansion(db, &element)
}

/// Skips the completion variants that are not visible from `context` or should be hidden
/// in completion.
pub fn filter_completion_variants_by_visibility<'a>(
    db: &'a RoverDb,
    context: &AnyRsElement,
    processor: &'a mut RsResolveProcessor<'_>,
) -> impl RsResolveProcessorBase<AnyScopeEntry> + 'a {
    let is_debugger_fragment = matches!(
        context.containing_file(db),
        Some(RsFileBase::CodeFragment(fragment)) if fragment.is_debugger_fragment()
    );
    let context = context.clone();
    let context_mod = context.containing_mod(db);
    processor.wrap_with_filter(move |e| {
        is_debugger_fragment || is_visible_completion_variant(db, &context, context_mod.as_ref(), e)
    })
}

fn is_visible_completion_variant(
    db: &RoverDb,
    context: &AnyRsElement,
    context_mod: Option<&AnyRsMod>,
    e: &AnyScopeEntry,
) -> bool {
    let element = e.element();
    if let Some(context_mod) = context_mod
        && is_visible_element_from(db, &element, context_mod) == Some(false)
    {
        return false;
    }
    if !e.is_visible_from(db, context) {
        return false;
    }
    if let Some(context_mod) = context_mod
        && let Some(owner) = element.cast::<AnyRsOuterAttributeOwner>()
        && owner.should_hide_element_in_completion(db, context, context_mod)
    {
        return false;
    }
    true
}

/// Whether `element` is visible from `mod_`, or `None` if the element has no visibility
/// (is not an `RsVisible`).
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

/// Skips attribute and derive procedural macros.
pub fn filter_not_attribute_and_derive_proc_macros<'a>(
    db: &'a RoverDb,
    processor: &'a mut RsResolveProcessor<'_>,
) -> impl RsResolveProcessorBase<AnyScopeEntry> + 'a {
    processor.wrap_with_filter(move |e| !is_attribute_or_derive_proc_macro(db, e))
}

fn is_attribute_or_derive_proc_macro(db: &RoverDb, e: &AnyScopeEntry) -> bool {
    e.element()
        .cast::<PsiNode<RsFunction>>()
        .is_some_and(|function| {
            function.is_proc_macro_def(db) && !function.is_bang_proc_macro_def(db)
        })
}

/// Passes only attribute procedural macros.
pub fn filter_attribute_proc_macros<'a>(
    db: &'a RoverDb,
    processor: &'a mut RsResolveProcessor<'_>,
) -> impl RsResolveProcessorBase<AnyScopeEntry> + 'a {
    processor.wrap_with_filter(move |e| is_attribute_proc_macro(db, e))
}

fn is_attribute_proc_macro(db: &RoverDb, e: &AnyScopeEntry) -> bool {
    e.element()
        .cast::<PsiNode<RsFunction>>()
        .is_some_and(|function| function.is_attribute_proc_macro_def(db))
}

/// Passes only derive procedural macros.
pub fn filter_derive_proc_macros<'a>(
    db: &'a RoverDb,
    processor: &'a mut RsResolveProcessor<'_>,
) -> impl RsResolveProcessorBase<AnyScopeEntry> + 'a {
    processor.wrap_with_filter(move |e| is_derive_proc_macro(db, e))
}

fn is_derive_proc_macro(db: &RoverDb, e: &AnyScopeEntry) -> bool {
    e.element()
        .cast::<PsiNode<RsFunction>>()
        .is_some_and(|function| function.is_custom_derive_proc_macro_def(db))
}

pub trait ProcessorsRsOuterAttributeOwnerExt {
    /// Whether the item should be hidden in completion at `context`: `#[doc(hidden)]` items of
    /// other modules and, on stable toolchains, unstable stdlib items.
    fn should_hide_element_in_completion(
        &self,
        db: &RoverDb,
        context: &AnyRsElement,
        context_mod: &AnyRsMod,
    ) -> bool;
}

impl ProcessorsRsOuterAttributeOwnerExt for AnyRsOuterAttributeOwner {
    fn should_hide_element_in_completion(
        &self,
        db: &RoverDb,
        context: &AnyRsElement,
        context_mod: &AnyRsMod,
    ) -> bool {
        if self.containing_mod(db).as_ref() == Some(context_mod) {
            return false;
        }

        if self.query_attributes(db).is_doc_hidden(db) {
            let is_derive_macro_in_import =
                context.ancestor_strict::<PsiNode<RsUseItem>>(db).is_some()
                    && self
                        .cast::<PsiNode<RsFunction>>()
                        .is_some_and(|function| function.is_custom_derive_proc_macro_def(db))
                    && self.containing_crate(db) != context_mod.containing_crate(db);
            if !is_derive_macro_in_import {
                return true;
            }
        }

        let Some(rustc_channel) = context_mod
            .cargo_project(db)
            .and_then(|project| Some(project.rustc_info()?.version.as_ref()?.channel))
        else {
            return false;
        };
        let show_unstable_items =
            rustc_channel != RustChannel::Stable && rustc_channel != RustChannel::Beta;
        if show_unstable_items {
            return false;
        }
        if self.containing_crate(db).origin() != PackageOrigin::Stdlib {
            return false;
        }

        stability(db, self) != RsStability::Stable
    }
}

/// The own stability of the item, or the stability of its impl or trait member. The absence
/// of `#[stable]` in stdlib means the item is unstable.
fn stability(db: &RoverDb, owner: &AnyRsOuterAttributeOwner) -> RsStability {
    if let Some(stability) = owner.query_attributes(db).stability(db) {
        return stability;
    }

    if let Some(abstractable) = owner.cast::<AnyRsAbstractable>()
        && let RsAbstractableOwner::Impl { impl_, .. } = abstractable.owner(db)
    {
        let owner_stability = impl_.query_attributes(db).stability(db);
        if owner_stability != Some(RsStability::Stable) {
            return owner_stability.unwrap_or(RsStability::Unstable);
        }
        if let Some(super_item) = abstractable.super_item(db) {
            return super_item
                .query_attributes(db)
                .stability(db)
                .unwrap_or(RsStability::Unstable);
        }
    }

    RsStability::Unstable
}
