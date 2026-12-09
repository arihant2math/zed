//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ImplLookup.kt

use std::cell::{OnceCell, RefCell};
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use rover_db::RoverDb;
use rover_db::cache::CacheNs;
use rover_syntax::generated::nodes::{RsImplItem, RsTraitItem, RsTypeAlias};
use rustc_hash::FxHashMap;

use crate::crate_::CrateRef;
use crate::psi::element::{AnyRsElement, AnyRsItemElement, PsiNode, RsElement};
use crate::psi::ext::{
    AnyOverloadableBinaryOperator, AnyRsGenericDeclaration, AnyRsPossibleMacroCall,
    AnyRsTraitOrImpl,
};
use crate::resolve::known_items::KnownItems;
use crate::resolve::rs_cached_impl_item::{MembersByName, RsCachedImplItem};
use crate::resolve::rs_impl_index_and_type_alias_cache::RsImplIndexAndTypeAliasCache;
use crate::types::bound_element::BoundElement;
use crate::types::consts::const_::{ArithmeticOp, CtConstParameter};
use crate::types::infer::{
    Autoderef, BoundConstness, Obligation, RsInferenceContext, TyWithObligations,
    TypeInferenceOptions,
};
use crate::types::substitution::{FxIndexMap, Substitution};
use crate::types::trait_ref::TraitRef;
use crate::types::ty::{Ty, TyProjection, TyTypeParameter, TypeFoldable};
use crate::types::ty_fingerprint::TyFingerprint;
use crate::utils::evaluation::ThreeValuedLogic;

pub const DEFAULT_RECURSION_LIMIT: usize = 128;

const IMPLS_FROM_NESTED_MACROS: CacheNs = CacheNs::new("IMPLS_FROM_NESTED_MACROS_KEY");

/// The trait type parameter of a trait with a single type parameter, like `Rhs` of
/// `trait Unsize<Rhs>`.
fn type_param_single(db: &RoverDb, trait_: &PsiNode<RsTraitItem>) -> Option<TyTypeParameter> {
    todo!()
}

/// Where the members of an associated item lookup come from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TraitImplSource {
    /// An impl block, directly defined in the code.
    ExplicitImpl(Arc<RsCachedImplItem>),
    /// `T: Trait`.
    TraitBound {
        value: PsiNode<RsTraitItem>,
        is_inherent: bool,
    },
    /// Like [`TraitImplSource::TraitBound`], but this is a bound for an associated type
    /// projection defined at the trait of the associated type:
    ///
    /// ```rust,ignore
    /// trait Foo where Self::Assoc: Bar {
    ///     type Assoc;            //^ the bound
    /// }
    /// ```
    ///
    /// or
    ///
    /// ```rust,ignore
    /// trait Foo {
    ///     type Assoc: Bar;
    /// }             //^ the bound
    /// ```
    ProjectionBound(PsiNode<RsTraitItem>),
    /// The trait is implemented for the item via a `#[derive]` attribute.
    Derived(PsiNode<RsTraitItem>),
    /// `dyn Trait`/`impl Trait` or a closure.
    Object(PsiNode<RsTraitItem>),
    /// Used only as a result of method pick. It means that method is resolved to multiple
    /// impls of the same trait (with different type parameter values), so all impls are
    /// collapsed to that trait. The specific impl is selected during type inference.
    Collapsed(PsiNode<RsTraitItem>),
    /// The trait is directly referenced in a UFCS path `TraitName::foo`, an impl should be
    /// selected during type inference.
    Trait(PsiNode<RsTraitItem>),
    /// A built-in trait impl, like `Clone` impl for tuples.
    Builtin(PsiNode<RsTraitItem>),
}

impl TraitImplSource {
    pub fn value(&self) -> AnyRsTraitOrImpl {
        match self {
            TraitImplSource::ExplicitImpl(cached_impl) => cached_impl.impl_.clone().into(),
            TraitImplSource::TraitBound { value, .. }
            | TraitImplSource::ProjectionBound(value)
            | TraitImplSource::Derived(value)
            | TraitImplSource::Object(value)
            | TraitImplSource::Collapsed(value)
            | TraitImplSource::Trait(value)
            | TraitImplSource::Builtin(value) => value.clone().into(),
        }
    }

    pub fn implemented_trait(&self, db: &RoverDb) -> Option<BoundElement<PsiNode<RsTraitItem>>> {
        todo!()
    }

    /// For `impl T for Foo` returns union of impl members and trait `T` members that are not
    /// overridden by the impl.
    pub fn impl_and_trait_expanded_members(&self, db: &RoverDb) -> Arc<MembersByName> {
        todo!()
    }

    pub fn is_inherent(&self) -> bool {
        match self {
            TraitImplSource::ExplicitImpl(cached_impl) => cached_impl.is_inherent(),
            TraitImplSource::TraitBound { is_inherent, .. } => *is_inherent,
            TraitImplSource::Object(_) => true,
            _ => false,
        }
    }

    /// The trait that must be in scope for the members of this source to be accessible.
    pub fn required_trait_in_scope(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        if self.is_inherent() {
            return None;
        }
        match self {
            TraitImplSource::ExplicitImpl(_) => {
                self.implemented_trait(db).map(|trait_| trait_.element)
            }
            TraitImplSource::TraitBound { value, .. }
            | TraitImplSource::ProjectionBound(value)
            | TraitImplSource::Derived(value)
            | TraitImplSource::Object(value)
            | TraitImplSource::Collapsed(value)
            | TraitImplSource::Trait(value)
            | TraitImplSource::Builtin(value) => Some(value.clone()),
        }
    }

    pub fn impl_(&self) -> Option<PsiNode<RsImplItem>> {
        match self {
            TraitImplSource::ExplicitImpl(cached_impl) => Some(cached_impl.impl_.clone()),
            _ => None,
        }
    }

    /// The self type of an [`TraitImplSource::ExplicitImpl`].
    pub fn type_(&self, db: &RoverDb) -> Option<Ty> {
        todo!()
    }
}

/// The members of `trait_` grouped by name.
fn collect_trait_members(db: &RoverDb, trait_: &PsiNode<RsTraitItem>) -> MembersByName {
    todo!()
}

/// When type checking, the `ParamEnv` tracks details about the set of where-clauses that are
/// in scope at this particular point.
///
/// The `ParamEnv` of an associated item (method) also contains the bounds of its trait/impl.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamEnv {
    Simple(SimpleParamEnv),
    Lazy(LazyParamEnv),
}

impl ParamEnv {
    pub const EMPTY: ParamEnv = ParamEnv::Simple(SimpleParamEnv {
        caller_bounds: Vec::new(),
    });

    pub fn bounds_for(&self, db: &RoverDb, ty: &Ty) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        match self {
            ParamEnv::Simple(env) => env.bounds_for(db, ty),
            ParamEnv::Lazy(env) => env.bounds_for(db, ty),
        }
    }

    /// The param env of `decl`, including the bounds of its trait or impl, with normalized
    /// associated types.
    pub fn build_for(db: &RoverDb, decl: &AnyRsItemElement) -> ParamEnv {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimpleParamEnv {
    caller_bounds: Vec<TraitRef>,
}

impl SimpleParamEnv {
    pub fn new(caller_bounds: Vec<TraitRef>) -> SimpleParamEnv {
        SimpleParamEnv { caller_bounds }
    }

    pub fn bounds_for(&self, db: &RoverDb, ty: &Ty) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        todo!()
    }
}

/// A param env computing the bounds of type parameters on demand. It is used inside trait
/// bounds and impl signatures, where computing the bounds eagerly leads to infinite recursion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LazyParamEnv {
    parent_item: AnyRsGenericDeclaration,
}

impl LazyParamEnv {
    pub fn new(parent_item: AnyRsGenericDeclaration) -> LazyParamEnv {
        LazyParamEnv { parent_item }
    }

    pub fn bounds_for(&self, db: &RoverDb, ty: &Ty) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        todo!()
    }
}

/// Selects trait impls and looks up associated items for types, relative to some location in
/// a crate. The handle is cheap to clone; clones share the caches.
#[derive(Clone)]
pub struct ImplLookup<'db>(Rc<ImplLookupData<'db>>);

impl fmt::Debug for ImplLookup<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ImplLookup")
    }
}

struct ImplLookupData<'db> {
    db: &'db RoverDb,
    containing_crate: CrateRef,
    items: KnownItems,
    param_env: ParamEnv,
    context: Option<AnyRsElement>,
    options: TypeInferenceOptions,
    trait_selection_cache: RefCell<FxHashMap<TraitRef, SelectionResult<SelectionCandidate>>>,
    find_impls_and_traits_cache: RefCell<FxHashMap<Ty, Rc<[TraitImplSource]>>>,
    index_cache: Arc<RsImplIndexAndTypeAliasCache>,
    fn_traits: Vec<PsiNode<RsTraitItem>>,
    fn_once_output: OnceCell<Option<PsiNode<RsTypeAlias>>>,
    deref_trait_and_target: Option<(PsiNode<RsTraitItem>, PsiNode<RsTypeAlias>)>,
    index_trait_and_output: OnceCell<Option<(PsiNode<RsTraitItem>, PsiNode<RsTypeAlias>)>>,
    into_iterator_trait_and_output: OnceCell<Option<(PsiNode<RsTraitItem>, PsiNode<RsTypeAlias>)>>,
    impls_from_nested_macros: OnceCell<Arc<ImplsByFingerprint>>,
    impls_filter: OnceCell<ImplsFilter>,
    ctx: OnceCell<RsInferenceContext<'db>>,
}

type ImplsByFingerprint = FxHashMap<TyFingerprint, Vec<Arc<RsCachedImplItem>>>;

/// Filters out the impls that can't be used during the type inference of const bodies inside
/// impl signatures:
///
/// ```rust,ignore
/// impl Foo< {0} > for Bar< {0} > {}
/// //        ~~~            ~~~
/// ```
///
/// This works around infinite recursion in const evaluation.
#[derive(Debug, Clone)]
enum ImplsFilter {
    ConstBodyInsideImplSignatureFilter {
        containing_crate: CrateRef,
        allow_inherent_impls: bool,
    },
    AllowAll,
}

impl ImplsFilter {
    fn can_process_impl(&self, impl_: &RsCachedImplItem) -> bool {
        match self {
            ImplsFilter::ConstBodyInsideImplSignatureFilter {
                containing_crate,
                allow_inherent_impls,
            } => {
                *allow_inherent_impls && impl_.is_inherent()
                    || !impl_.containing_crates.contains(containing_crate)
            }
            ImplsFilter::AllowAll => true,
        }
    }
}

impl<'db> ImplLookup<'db> {
    pub fn new(
        db: &'db RoverDb,
        containing_crate: CrateRef,
        items: KnownItems,
        param_env: ParamEnv,
        context: Option<AnyRsElement>,
        options: TypeInferenceOptions,
    ) -> ImplLookup<'db> {
        todo!()
    }

    /// The lookup for the location of `psi`: the param env is the one of the enclosing item.
    pub fn relative_to(db: &'db RoverDb, psi: &impl RsElement) -> ImplLookup<'db> {
        todo!()
    }

    pub fn db(&self) -> &'db RoverDb {
        self.0.db
    }

    pub fn items(&self) -> &KnownItems {
        &self.0.items
    }

    /// The inference context used for trait selection.
    pub fn ctx(&self) -> &RsInferenceContext<'db> {
        todo!()
    }

    fn fn_once_output(&self) -> Option<&PsiNode<RsTypeAlias>> {
        todo!()
    }

    fn index_trait_and_output(&self) -> Option<&(PsiNode<RsTraitItem>, PsiNode<RsTypeAlias>)> {
        todo!()
    }

    fn into_iterator_trait_and_output(
        &self,
    ) -> Option<&(PsiNode<RsTraitItem>, PsiNode<RsTypeAlias>)> {
        todo!()
    }

    fn impls_from_nested_macros(&self) -> &ImplsByFingerprint {
        todo!()
    }

    fn impls_filter(&self) -> &ImplsFilter {
        todo!()
    }

    pub fn get_env_bound_transitively_for(
        &self,
        ty: &Ty,
    ) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        self.0.param_env.bounds_for(self.0.db, ty)
    }

    /// The impls and traits whose members are accessible on `ty`. Inherent impls come first.
    pub fn find_impls_and_traits(&self, ty: &Ty) -> Vec<TraitImplSource> {
        todo!()
    }

    fn raw_find_impls_and_traits(&self, ty: &Ty) -> Vec<TraitImplSource> {
        todo!()
    }

    fn find_derived_traits(&self, ty: &Ty) -> Vec<PsiNode<RsTraitItem>> {
        todo!()
    }

    fn find_explicit_impls(
        &self,
        self_ty: &Ty,
        processor: &mut dyn FnMut(&Arc<RsCachedImplItem>) -> bool,
    ) -> bool {
        todo!()
    }

    fn find_explicit_impls_without_aliases(
        &self,
        self_ty: &Ty,
        tyf: &TyFingerprint,
        processor: &mut dyn FnMut(&Arc<RsCachedImplItem>) -> bool,
    ) -> bool {
        todo!()
    }

    fn process_ty_fingerprints_with_aliases(
        &self,
        self_ty: &Ty,
        processor: &mut dyn FnMut(&TyFingerprint) -> bool,
    ) -> bool {
        todo!()
    }

    fn find_potential_impls(&self, tyf: &TyFingerprint) -> Vec<Arc<RsCachedImplItem>> {
        todo!()
    }

    fn find_potential_aliases(&self, tyf: &TyFingerprint) -> Arc<[smol_str::SmolStr]> {
        self.0.index_cache.find_potential_aliases(self.0.db, tyf)
    }

    fn use_impls_from_crate(&self, crates: &[CrateRef]) -> bool {
        todo!()
    }

    fn can_combine_types(
        &self,
        ty1: &Ty,
        ty2: &Ty,
        generics_for_ty2: &[TyTypeParameter],
        const_generics_for_ty2: &[CtConstParameter],
    ) -> bool {
        todo!()
    }

    /// The impls for a generic type: `impl<T> Trait for T {}`.
    fn find_blanket_impls(&self) -> Vec<Arc<RsCachedImplItem>> {
        todo!()
    }

    /// Checks that the trait can be selected on any deref level of the self type, e.g. for
    /// `&&T` for `&&T`, `&T` and `T`.
    pub fn can_select_with_deref(&self, ref_: &TraitRef, recursion_depth: usize) -> bool {
        todo!()
    }

    pub fn can_select(&self, ref_: &TraitRef, recursion_depth: usize) -> bool {
        self.select_strict_without_confirm(ref_, recursion_depth)
            .is_ok()
    }

    /// Same as [`ImplLookup::select`], but strictly evaluates all obligations (checks trait
    /// bounds) of impls.
    pub fn select_strict(
        &self,
        ref_: &TraitRef,
        recursion_depth: usize,
    ) -> SelectionResult<Selection> {
        todo!()
    }

    fn select_strict_without_confirm(
        &self,
        ref_: &TraitRef,
        recursion_depth: usize,
    ) -> SelectionResult<SelectionCandidate> {
        todo!()
    }

    pub fn select(&self, ref_: &TraitRef, recursion_depth: usize) -> SelectionResult<Selection> {
        self.select_with_constness(ref_, BoundConstness::NotConst, recursion_depth)
    }

    /// If the trait ref is something like `T: Foo<U>`, selects an impl of the trait `Foo<U>`
    /// for the type `T`, i.e. `impl Foo<U> for T {}`.
    pub fn select_with_constness(
        &self,
        ref_: &TraitRef,
        constness: BoundConstness,
        recursion_depth: usize,
    ) -> SelectionResult<Selection> {
        todo!()
    }

    fn select_without_confirm(
        &self,
        ref_: &TraitRef,
        constness: BoundConstness,
        recursion_depth: usize,
    ) -> SelectionResult<SelectionCandidate> {
        todo!()
    }

    fn select_candidate(
        &self,
        ref_: &TraitRef,
        recursion_depth: usize,
    ) -> SelectionResult<SelectionCandidate> {
        todo!()
    }

    /// Replaces the inference variables by fresh ones numbered in order of appearance, so that
    /// independent cache lookups treat `S<A, B, A>` and `S<B, A, B>` as the same.
    fn freshen<T: TypeFoldable>(&self, ty: &T) -> T {
        todo!()
    }

    fn can_evaluate_obligations(
        &self,
        ref_: &TraitRef,
        candidate: &SelectionCandidate,
        recursion_depth: usize,
    ) -> bool {
        todo!()
    }

    fn candidate_should_be_dropped_in_favor_of(
        &self,
        self_ty: &Ty,
        victim: &SelectionCandidate,
        other: &SelectionCandidate,
    ) -> bool {
        todo!()
    }

    fn assemble_candidates(&self, ref_: &TraitRef) -> SelectionCandidateSet {
        todo!()
    }

    fn assemble_builtin_bound_candidates(
        &self,
        conditions: BuiltinImplConditions,
        candidates: &mut SelectionCandidateSet,
    ) {
        todo!()
    }

    fn copy_clone_conditions(&self, self_ty: &Ty) -> BuiltinImplConditions {
        todo!()
    }

    fn sized_conditions(&self, ref_: &TraitRef) -> BuiltinImplConditions {
        todo!()
    }

    fn assemble_fn_pointer_candidates(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
    ) {
        todo!()
    }

    fn get_ty_function_impls(&self, ty: &Ty) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        todo!()
    }

    fn assemble_candidates_from_object_ty(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
    ) {
        todo!()
    }

    fn assemble_candidates_from_projected_tys(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
    ) {
        todo!()
    }

    fn assemble_candidates_from_caller_bounds(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
    ) {
        todo!()
    }

    fn assemble_candidates_from_impls(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
    ) {
        todo!()
    }

    fn process_candidates_from_impls(
        &self,
        ref_: &TraitRef,
        processor: &mut dyn FnMut(SelectionCandidate) -> bool,
    ) -> bool {
        todo!()
    }

    fn assemble_impl_candidates_without_aliases(
        &self,
        ref_: &TraitRef,
        tyf: &TyFingerprint,
        processor: &mut dyn FnMut(SelectionCandidate) -> bool,
    ) -> bool {
        todo!()
    }

    fn try_select_candidate(
        &self,
        cached_impl: &RsCachedImplItem,
        ref_: &TraitRef,
    ) -> Option<SelectionCandidate> {
        todo!()
    }

    fn assemble_derived_candidates(&self, ref_: &TraitRef, candidates: &mut SelectionCandidateSet) {
        todo!()
    }

    fn assemble_candidates_for_unsizing(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
    ) {
        todo!()
    }

    fn assemble_candidates_from_auto_impls(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
    ) {
        todo!()
    }

    fn confirm_candidate(
        &self,
        ref_: &TraitRef,
        candidate: &SelectionCandidate,
        recursion_depth: usize,
    ) -> SelectionResult<Selection> {
        todo!()
    }

    fn confirm_builtin_candidate(
        &self,
        ref_: &TraitRef,
        recursion_depth: usize,
        has_nested: bool,
    ) -> Selection {
        todo!()
    }

    fn collect_predicates_for_types(
        &self,
        recursion_depth: usize,
        trait_: &PsiNode<RsTraitItem>,
        types: &[Ty],
    ) -> Vec<Obligation> {
        todo!()
    }

    fn confirm_param_candidate(
        &self,
        ref_: &TraitRef,
        bound: &BoundElement<PsiNode<RsTraitItem>>,
    ) -> Selection {
        todo!()
    }

    fn confirm_impl_candidate(
        &self,
        ref_: &TraitRef,
        candidate: &ImplCandidate,
        recursion_depth: usize,
    ) -> Selection {
        todo!()
    }

    fn confirm_derived_candidate(
        &self,
        ref_: &TraitRef,
        item: &PsiNode<RsTraitItem>,
        recursion_depth: usize,
    ) -> Selection {
        todo!()
    }

    fn confirm_projection_candidate(
        &self,
        ref_: &TraitRef,
        bound: &BoundElement<PsiNode<RsTraitItem>>,
    ) -> Selection {
        todo!()
    }

    fn confirm_object_candidate(&self, ref_: &TraitRef) -> Selection {
        todo!()
    }

    fn confirm_builtin_unsize_candidate(
        &self,
        ref_: &TraitRef,
        recursion_depth: usize,
    ) -> SelectionResult<Selection> {
        todo!()
    }

    fn confirm_fn_pointer_candidate(&self, ref_: &TraitRef) -> Selection {
        todo!()
    }

    /// The autoderef sequence of `base_ty`.
    pub fn coercion_sequence(&self, base_ty: Ty) -> Autoderef<'_, 'db> {
        todo!()
    }

    pub fn deref(&self, ty: &Ty) -> Option<TyWithObligations<Ty>> {
        todo!()
    }

    fn find_deref_target(&self, ty: &Ty) -> Option<TyWithObligations<Ty>> {
        todo!()
    }

    pub fn find_iterator_item_type(&self, ty: &Ty) -> Option<TyWithObligations<Ty>> {
        todo!()
    }

    pub fn find_index_output_type(
        &self,
        container_type: &Ty,
        index_type: &Ty,
    ) -> Option<TyWithObligations<Ty>> {
        todo!()
    }

    pub fn find_arithmetic_binary_expr_output_type(
        &self,
        lhs_type: &Ty,
        rhs_type: &Ty,
        op: ArithmeticOp,
    ) -> Option<TyWithObligations<Ty>> {
        todo!()
    }

    fn select_projection_trait_and_output(
        &self,
        trait_and_output: &(PsiNode<RsTraitItem>, PsiNode<RsTypeAlias>),
        self_ty: &Ty,
        subst: &[Ty],
    ) -> SelectionResult<Option<TyWithObligations<Ty>>> {
        todo!()
    }

    pub fn select_projection(
        &self,
        ref_: &TraitRef,
        assoc_type: &BoundElement<PsiNode<RsTypeAlias>>,
        recursion_depth: usize,
    ) -> SelectionResult<Option<TyWithObligations<Ty>>> {
        todo!()
    }

    pub fn select_projection_ty_projection(
        &self,
        projection_ty: &TyProjection,
        recursion_depth: usize,
    ) -> SelectionResult<Option<TyWithObligations<Ty>>> {
        todo!()
    }

    pub fn select_projection_strict(
        &self,
        ref_: &TraitRef,
        assoc_type: &BoundElement<PsiNode<RsTypeAlias>>,
        recursion_depth: usize,
    ) -> SelectionResult<Option<TyWithObligations<Ty>>> {
        todo!()
    }

    pub fn select_projection_strict_with_deref(
        &self,
        ref_: &TraitRef,
        assoc_type: &BoundElement<PsiNode<RsTypeAlias>>,
        recursion_depth: usize,
    ) -> SelectionResult<Option<TyWithObligations<Ty>>> {
        todo!()
    }

    /// The values of all associated types of the trait (including the ones of its super
    /// traits) for the self type of `ref_`, if the trait is implemented.
    pub fn select_all_projections_strict(
        &self,
        ref_: &TraitRef,
    ) -> Option<FxIndexMap<PsiNode<RsTypeAlias>, Ty>> {
        todo!()
    }

    fn lookup_associated_type(
        &self,
        self_ty: &Ty,
        res: &Selection,
        assoc_type: &BoundElement<PsiNode<RsTypeAlias>>,
    ) -> Option<Ty> {
        todo!()
    }

    fn lookup_assoc_type_in_selection(
        &self,
        selection: &Selection,
        assoc_def: &BoundElement<PsiNode<RsTypeAlias>>,
    ) -> Option<Ty> {
        todo!()
    }

    fn subst_from_trait_to_impl(
        &self,
        bound_assoc_def: &BoundElement<PsiNode<RsTypeAlias>>,
        assoc_impl: &PsiNode<RsTypeAlias>,
    ) -> Substitution {
        todo!()
    }

    fn lookup_assoc_type_in_bounds(
        &self,
        bounds: &[BoundElement<PsiNode<RsTraitItem>>],
        trait_: &AnyRsTraitOrImpl,
        assoc_type: &BoundElement<PsiNode<RsTypeAlias>>,
    ) -> Option<Ty> {
        todo!()
    }

    fn select_overloaded_op(
        &self,
        lhs_type: &Ty,
        rhs_type: &Ty,
        op: AnyOverloadableBinaryOperator,
    ) -> SelectionResult<Selection> {
        todo!()
    }

    pub fn find_overloaded_op_impl(
        &self,
        lhs_type: &Ty,
        rhs_type: &Ty,
        op: AnyOverloadableBinaryOperator,
    ) -> Option<AnyRsTraitOrImpl> {
        self.select_overloaded_op(lhs_type, rhs_type, op)
            .ok()
            .map(|selection| selection.impl_)
    }

    /// `ty` as a function type: either `ty` itself if it is a function type, or a function
    /// pointer type built from the `Fn*` trait implemented for `ty`.
    pub fn as_ty_function(&self, ty: &Ty) -> Option<TyWithObligations<Ty>> {
        todo!()
    }

    /// The function pointer type corresponding to an `Fn*` trait bound.
    pub fn as_ty_function_bound_element(
        &self,
        ref_: &BoundElement<PsiNode<RsTraitItem>>,
    ) -> Option<Ty> {
        self.as_function_type(ref_)
    }

    /// If `ty` is a `Future` or convertible into a `Future` (i.e. `IntoFuture`), the type of
    /// that future's output. `IntoFuture` is used for Rust versions which support it.
    ///
    /// The output is `TyUnknown` if `ty` is not convertible into a future or if the `Future`
    /// and `IntoFuture` lang items are missing.
    pub fn lookup_future_output_ty(&self, ty: &Ty, strict: bool) -> TyWithObligations<Ty> {
        todo!()
    }

    /// All types are treated as sized if the `Sized` trait is not found. This suppresses
    /// error noise in the case of the toolchain misconfiguration.
    pub fn is_sized(&self, ty: &Ty) -> bool {
        todo!()
    }

    pub fn is_deref(&self, ty: &Ty) -> ThreeValuedLogic {
        self.is_trait_implemented(ty, self.0.items.deref(self.0.db), &[])
    }

    pub fn is_copy(&self, ty: &Ty) -> ThreeValuedLogic {
        self.is_trait_implemented(ty, self.0.items.copy(self.0.db), &[])
    }

    pub fn is_clone(&self, ty: &Ty) -> ThreeValuedLogic {
        self.is_trait_implemented(ty, self.0.items.clone(self.0.db), &[])
    }

    pub fn is_debug(&self, ty: &Ty) -> ThreeValuedLogic {
        self.is_trait_implemented(ty, self.0.items.debug(self.0.db), &[])
    }

    pub fn is_default(&self, ty: &Ty) -> ThreeValuedLogic {
        self.is_trait_implemented(ty, self.0.items.default(self.0.db), &[])
    }

    pub fn is_eq(&self, ty: &Ty) -> ThreeValuedLogic {
        self.is_trait_implemented(ty, self.0.items.eq(self.0.db), &[])
    }

    pub fn is_partial_eq(&self, ty: &Ty, rhs_type: &Ty) -> ThreeValuedLogic {
        self.is_trait_implemented(
            ty,
            self.0.items.partial_eq(self.0.db),
            std::slice::from_ref(rhs_type),
        )
    }

    pub fn is_into_iterator(&self, ty: &Ty) -> ThreeValuedLogic {
        self.is_trait_implemented(ty, self.0.items.into_iterator(self.0.db), &[])
    }

    pub fn is_drop(&self, ty: &Ty) -> ThreeValuedLogic {
        self.is_trait_implemented(ty, self.0.items.drop(self.0.db), &[])
    }

    pub fn is_index(&self, ty: &Ty, index_type: &Ty) -> ThreeValuedLogic {
        self.is_trait_implemented(
            ty,
            self.0.items.index(self.0.db),
            std::slice::from_ref(index_type),
        )
    }

    /// `Unknown` if the trait is not found.
    fn is_trait_implemented(
        &self,
        ty: &Ty,
        trait_: Option<PsiNode<RsTraitItem>>,
        subst: &[Ty],
    ) -> ThreeValuedLogic {
        todo!()
    }

    fn as_function_type(&self, bound: &BoundElement<PsiNode<RsTraitItem>>) -> Option<Ty> {
        todo!()
    }
}

#[derive(Debug, Default)]
struct SelectionCandidateSet {
    list: Vec<SelectionCandidate>,
    ambiguous: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SelectionResult<T> {
    Err,
    Ambiguous(Vec<SelectionCandidate>),
    Ok(T),
}

impl<T> SelectionResult<T> {
    pub fn ok(self) -> Option<T> {
        match self {
            SelectionResult::Ok(result) => Some(result),
            SelectionResult::Err | SelectionResult::Ambiguous(_) => None,
        }
    }

    pub fn is_ok(&self) -> bool {
        matches!(self, SelectionResult::Ok(_))
    }

    pub fn map<R>(self, action: impl FnOnce(T) -> R) -> SelectionResult<R> {
        match self {
            SelectionResult::Err => SelectionResult::Err,
            SelectionResult::Ambiguous(candidates) => SelectionResult::Ambiguous(candidates),
            SelectionResult::Ok(result) => SelectionResult::Ok(action(result)),
        }
    }

    pub fn and_then<R>(self, action: impl FnOnce(T) -> SelectionResult<R>) -> SelectionResult<R> {
        match self {
            SelectionResult::Err => SelectionResult::Err,
            SelectionResult::Ambiguous(candidates) => SelectionResult::Ambiguous(candidates),
            SelectionResult::Ok(result) => action(result),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Selection {
    pub impl_: AnyRsTraitOrImpl,
    pub nested_obligations: Vec<Obligation>,
    pub subst: Substitution,
}

impl Selection {
    pub fn new(
        impl_: AnyRsTraitOrImpl,
        nested_obligations: Vec<Obligation>,
        subst: Substitution,
    ) -> Selection {
        Selection {
            impl_,
            nested_obligations,
            subst,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SelectionCandidate {
    BuiltinCandidate {
        /// `false` if there are no *further* obligations.
        has_nested: bool,
    },
    ParamCandidate {
        bound: BoundElement<PsiNode<RsTraitItem>>,
    },
    ImplCandidate(ImplCandidate),
    ProjectionCandidate {
        bound: BoundElement<PsiNode<RsTraitItem>>,
    },
    /// See `ImplLookup::get_ty_function_impls`.
    FnPointerCandidate,
    ObjectCandidate,
    BuiltinUnsizeCandidate,
    ConstDestructCandidate,
}

impl SelectionCandidate {
    /// See [`Ty::is_equivalent_to`].
    pub fn is_equivalent_to(&self, other: &SelectionCandidate) -> bool {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ImplCandidate {
    ExplicitImpl(ImplCandidateExplicitImpl),
    DerivedTrait { item: PsiNode<RsTraitItem> },
}

/// A candidate impl:
///
/// ```text
/// impl<A, B> Foo<A> for Bar<B> {}
/// |   |      |          |
/// |   |      |          formal_self_ty
/// |   |      formal_trait
/// |   subst
/// impl_
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImplCandidateExplicitImpl {
    pub impl_: PsiNode<RsImplItem>,
    pub formal_self_ty: Ty,
    pub formal_trait: BoundElement<PsiNode<RsTraitItem>>,
    /// `true` for a negative impl: `impl !Sync for Foo {}`.
    pub is_negative_impl: bool,
}

impl ImplCandidateExplicitImpl {
    pub fn prepare_subst_and_trait_ref(
        &self,
        db: &RoverDb,
        ctx: &RsInferenceContext<'_>,
        recursion_depth: usize,
    ) -> (Substitution, TraitRef, Vec<Obligation>) {
        todo!()
    }
}

/// When does the builtin impl for `T: Trait` apply?
#[derive(Debug, Clone)]
enum BuiltinImplConditions {
    /// The impl is conditional on `T1, T2, ...: Trait`.
    Where(Vec<Ty>),
    /// There is no built-in impl. There may be some other candidate (a where-clause or
    /// user-defined impl).
    None,
    /// It is unknown whether there is an impl.
    Ambiguous,
}

fn prepare_subst_and_trait_ref_raw(
    ctx: &RsInferenceContext<'_>,
    type_generics: &[TyTypeParameter],
    const_generics: &[CtConstParameter],
    formal_self_ty: &Ty,
    formal_trait: &BoundElement<PsiNode<RsTraitItem>>,
    recursion_depth: usize,
) -> (Substitution, TraitRef, Vec<Obligation>) {
    todo!()
}

fn with_obligations<T>(value: T, obligations: Vec<Obligation>) -> TyWithObligations<T> {
    todo!()
}

/// The impls expanded from macro calls in the function (or injected file) `element`. Impls
/// expanded from macro calls inside function bodies are not indexed, so they have to be
/// collected manually to be taken into account during type inference.
fn impls_from_nested_macros(db: &RoverDb, element: &AnyRsElement) -> Arc<ImplsByFingerprint> {
    todo!()
}

fn do_get_impls_from_nested_macros(db: &RoverDb, element: &AnyRsElement) -> ImplsByFingerprint {
    todo!()
}

fn collect_nested_macro_calls_and_impls(
    db: &RoverDb,
    root: &AnyRsElement,
    macro_calls: &mut Vec<AnyRsPossibleMacroCall>,
    impls: Option<&mut Vec<PsiNode<RsImplItem>>>,
) {
    todo!()
}
