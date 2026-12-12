//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ImplLookup.kt

use std::cell::{Cell, OnceCell, RefCell};
use std::fmt;
use std::hash::Hash;
use std::rc::Rc;
use std::sync::Arc;

use rover_base::cancel::check_canceled_current;
use rover_base::openapiext::test_assert;
use rover_base::stdext::collections::CollectionsIteratorExt;
use rover_cargo::project::workspace::PackageOrigin;
use rover_db::RoverDb;
use rover_db::cache::{CacheKey, CacheNs, Deps};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlock, RsFunction, RsImplItem, RsPathType, RsTraitItem, RsTraitRef, RsTypeAlias,
    RsTypeReference,
};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::crate_::CrateRef;
use crate::injected::RsDoctestLanguageInjectorRsElementExt;
use crate::psi::element::{
    AnyRsElement, AnyRsInferenceContextOwner, AnyRsItemElement, FromPsiNode, PsiElement, PsiNode,
    RsElement, RsNode,
};
use crate::psi::ext::{
    AnyOverloadableBinaryOperator, AnyRsAbstractable, AnyRsAttrProcMacroOwner,
    AnyRsGenericDeclaration, AnyRsPossibleMacroCall, AnyRsTraitOrImpl, OverloadableBinaryOperator,
    PathKind, RsAbstractableExt, RsAbstractableOwner, RsElementExt, RsFieldDecl, RsFieldsOwnerExt,
    RsFunctionExt, RsGenericDeclaration, RsGenericDeclarationExt, RsMacroCallExt, RsMembersExt,
    RsNamedElement, RsPathExt, RsPolyboundExt, RsPossibleMacroCallExt, RsReferenceElement,
    RsStructItemExt, RsStructKind, RsStructOrEnumItemElementExt, RsTraitItemBoundElementExt,
    RsTraitItemExt, RsTraitOrImpl, RsTraitRefExt, RsTypeDeclarationElement, RsTypeParameterExt,
    RsTypeReferenceExt,
};
use crate::psi::proc_macro_attribute::ProcMacroAttribute;
use crate::resolve::known_items::{KnownItems, KnownItemsRsElementExt};
use crate::resolve::rs_cached_impl_item::{MembersByName, RsCachedImplItem};
use crate::resolve::rs_impl_index_and_type_alias_cache::RsImplIndexAndTypeAliasCache;
use crate::resolve2::crate_impls::{ImplsDefMap, impls_def_maps};
use crate::types::bound_element::BoundElement;
use crate::types::consts::const_::{
    ArithmeticOp, Const, ConstKind, CtConstParameter, CtInferVar, FreshCtInferVar,
};
use crate::types::extensions::{ExtensionsPsiElementExt, ExtensionsRsTypeReferenceExt};
use crate::types::infer::{
    Autoderef, BoundConstness, FoldExt, FulfillmentContext, Obligation, Predicate,
    RsInferenceContext, TyWithObligations, TypeInferenceMarks, TypeInferenceOptions,
    TypeInferenceRsGenericDeclarationExt, TypeInferenceWalkerKnownItemsExt,
};
use crate::types::substitution::{FxIndexMap, Substitution, TypeSubstExt};
use crate::types::trait_ref::TraitRef;
use crate::types::ty::{
    FnSig, FreshTyInfer, Ty, TyFunctionPointer, TyInfer, TyKind, TyProjection, TyTraitObject,
    TyTuple, TyTypeParameter, TypeFoldable, TypeParameter, Unsafety,
};
use crate::types::ty_fingerprint::TyFingerprint;
use crate::utils::evaluation::ThreeValuedLogic;

pub const DEFAULT_RECURSION_LIMIT: usize = 128;

/// The maximum number of uncached trait selections performed on behalf of one outermost
/// selection. Exceeding it is treated like exceeding [`DEFAULT_RECURSION_LIMIT`]: type-level
/// arithmetic (`typenum`, `generic-array`) and overlapping impls distinguished only by where
/// clauses can otherwise branch exponentially within the recursion limit.
pub const MAX_SELECTION_STEPS: usize = 1024;

const IMPLS_FROM_NESTED_MACROS: CacheNs = CacheNs::new("IMPLS_FROM_NESTED_MACROS_KEY");

const TRAIT_MEMBERS: CacheNs = CacheNs::new("TRAIT_IMPL_SOURCE_TRAIT_MEMBERS");

/// The trait type parameter of a trait with a single type parameter, like `Rhs` of
/// `trait Unsize<Rhs>`.
fn type_param_single(db: &RoverDb, trait_: &PsiNode<RsTraitItem>) -> Option<TyTypeParameter> {
    match trait_.type_parameters(db).as_slice() {
        [it] => Some(TyTypeParameter::named(db, it)),
        _ => None,
    }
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

    /// The trait whose members this source provides: the trait itself, or the implemented
    /// trait of an impl.
    fn trait_value(&self) -> Option<&PsiNode<RsTraitItem>> {
        match self {
            TraitImplSource::ExplicitImpl(_) => None,
            TraitImplSource::TraitBound { value, .. }
            | TraitImplSource::ProjectionBound(value)
            | TraitImplSource::Derived(value)
            | TraitImplSource::Object(value)
            | TraitImplSource::Collapsed(value)
            | TraitImplSource::Trait(value)
            | TraitImplSource::Builtin(value) => Some(value),
        }
    }

    pub fn implemented_trait(&self, db: &RoverDb) -> Option<BoundElement<PsiNode<RsTraitItem>>> {
        match self {
            TraitImplSource::ExplicitImpl(cached_impl) => cached_impl.implemented_trait(db),
            _ => self.value().implemented_trait(db),
        }
    }

    /// For `impl T for Foo` returns union of impl members and trait `T` members that are not
    /// overridden by the impl.
    pub fn impl_and_trait_expanded_members(&self, db: &RoverDb) -> Arc<MembersByName> {
        match self {
            TraitImplSource::ExplicitImpl(cached_impl) => {
                cached_impl.impl_and_trait_expanded_members(db)
            }
            _ => {
                let trait_ = self
                    .trait_value()
                    .expect("invariant: a non-impl source is a trait");
                db.cached(
                    CacheKey::new(TRAIT_MEMBERS, trait_.node_key()),
                    Deps::RUST_STRUCTURE.with_tree(trait_.tree_id()),
                    || Arc::new(collect_trait_members(db, trait_)),
                )
            }
        }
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
        match self {
            TraitImplSource::ExplicitImpl(cached_impl) => cached_impl
                .type_and_generics(db)
                .map(|(type_, _, _)| type_.clone()),
            _ => None,
        }
    }
}

/// The members of `trait_` grouped by name.
fn collect_trait_members(db: &RoverDb, trait_: &PsiNode<RsTraitItem>) -> MembersByName {
    let Some(members) = trait_.members(db) else {
        return MembersByName::default();
    };
    let members = members.expanded_members(db);
    let mut members_map =
        MembersByName::with_capacity_and_hasher(members.len(), Default::default());
    for member in members {
        let Some(name) = member.name(db) else {
            continue;
        };
        members_map.entry(name).or_default().push(member);
    }
    members_map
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
        let mut raw_bounds = Vec::new();
        if let Some(generic_decl) = AnyRsGenericDeclaration::from_psi_node(decl.psi()) {
            raw_bounds.extend(generic_decl.bounds(db));
            if let AnyRsGenericDeclaration::TraitItem(trait_) = &generic_decl {
                raw_bounds.push(TraitRef::new(
                    Ty::from(TyTypeParameter::self_()),
                    trait_.with_default_subst(db),
                ));
            }
        }
        if let Some(abstractable) = AnyRsAbstractable::from_psi_node(decl.psi()) {
            match abstractable.owner(db) {
                RsAbstractableOwner::Trait(trait_) => {
                    raw_bounds.push(TraitRef::new(
                        Ty::from(TyTypeParameter::self_()),
                        trait_.with_default_subst(db),
                    ));
                    raw_bounds.extend(AnyRsGenericDeclaration::from(trait_).bounds(db));
                }
                RsAbstractableOwner::Impl { impl_, .. } => {
                    raw_bounds.extend(AnyRsGenericDeclaration::from(impl_).bounds(db));
                }
                RsAbstractableOwner::Free | RsAbstractableOwner::Foreign => {}
            }
        }
        let raw_bounds = distinct(raw_bounds.iter().flat_map(|it| it.flatten_hierarchy(db)));

        if raw_bounds.len() <= 1 {
            return if raw_bounds.is_empty() {
                ParamEnv::EMPTY
            } else {
                ParamEnv::Simple(SimpleParamEnv::new(raw_bounds))
            };
        }

        let lookup = ImplLookup::new(
            db,
            decl.containing_crate(db),
            decl.known_items(db),
            ParamEnv::Simple(SimpleParamEnv::new(raw_bounds.clone())),
            None,
            TypeInferenceOptions::default(),
        );
        let ctx = lookup.ctx();
        let bounds = raw_bounds
            .iter()
            .map(|it| {
                let normalized = ctx.normalize_associated_types_in(&lookup, it, 0);
                ctx.fulfill
                    .register_predicate_obligations(ctx, normalized.obligations);
                normalized.value
            })
            .collect::<Vec<_>>();
        ctx.fulfill.select_where_possible(ctx, &lookup);

        ParamEnv::Simple(SimpleParamEnv::new(
            bounds.iter().map(|it| ctx.fully_resolve(it)).collect(),
        ))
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

    pub fn bounds_for(&self, _db: &RoverDb, ty: &Ty) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        self.caller_bounds
            .iter()
            .filter(|it| it.self_ty.is_equivalent_to(Some(ty)))
            .map(|it| it.trait_.clone())
            .collect()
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
        let TyKind::TypeParameter(type_parameter) = ty.kind() else {
            return Vec::new();
        };
        let where_preds = || {
            self.parent_item
                .where_clause(db)
                .map(|it| it.where_pred_list(db))
                .unwrap_or_default()
        };
        let pred_path = |pred: &PsiNode<rover_syntax::generated::nodes::RsWherePred>| {
            pred.type_reference(db)
                .map(|it| it.skip_parens(db))
                .and_then(|it| it.cast::<RsPathType>())
                .and_then(|it| it.path(db))
        };
        let preds = match &type_parameter.parameter {
            TypeParameter::Named(parameter) => {
                if parameter.owner(db).as_ref() != Some(&self.parent_item) {
                    where_preds()
                        .into_iter()
                        .filter(|pred| {
                            pred_path(pred)
                                .and_then(|path| path.reference(db))
                                .and_then(|reference| reference.resolve(db))
                                .is_some_and(|it| it.node_key() == parameter.node_key())
                        })
                        .collect()
                } else {
                    Vec::new()
                }
            }
            TypeParameter::Self_ => {
                if AnyRsTraitOrImpl::from_psi_node(self.parent_item.psi()).is_none() {
                    where_preds()
                        .into_iter()
                        .filter(|pred| {
                            pred_path(pred)
                                .is_some_and(|path| path.path_kind(db) == PathKind::CSelf)
                        })
                        .collect()
                } else {
                    Vec::new()
                }
            }
        };
        let additional_bounds = preds
            .into_iter()
            .flat_map(|pred| {
                pred.type_param_bounds(db)
                    .map(|it| it.polybound_list(db))
                    .unwrap_or_default()
            })
            .filter_map(|polybound| {
                if polybound.relaxes_sized(db) {
                    return None;
                }
                polybound
                    .bound(db)?
                    .trait_ref(db)?
                    .resolve_to_bound_trait(db)
            });
        #[allow(deprecated)]
        let mut bounds = type_parameter.get_trait_bounds_transitively(db);
        bounds.extend(additional_bounds);
        bounds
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
    /// The freshened trait refs whose selection is in progress, outermost first.
    selection_stack: RefCell<Vec<TraitRef>>,
    selection_state: Cell<SelectionState>,
    find_impls_and_traits_cache: RefCell<FxHashMap<Ty, Rc<[TraitImplSource]>>>,
    /// The impls [`ImplLookup::find_potential_impls`] found for a fingerprint.
    potential_impls_cache: RefCell<FxHashMap<TyFingerprint, Rc<[Arc<RsCachedImplItem>]>>>,
    index_cache: Arc<RsImplIndexAndTypeAliasCache>,
    impls_def_maps: OnceCell<Vec<ImplsDefMap>>,
    fn_traits: Vec<PsiNode<RsTraitItem>>,
    fn_once_output: OnceCell<Option<PsiNode<RsTypeAlias>>>,
    async_fn_traits: Vec<PsiNode<RsTraitItem>>,
    async_fn_assoc_types: OnceCell<Option<AsyncFnAssocTypes>>,
    deref_trait_and_target: Option<(PsiNode<RsTraitItem>, PsiNode<RsTypeAlias>)>,
    index_trait_and_output: OnceCell<Option<(PsiNode<RsTraitItem>, PsiNode<RsTypeAlias>)>>,
    into_iterator_trait_and_output: OnceCell<Option<(PsiNode<RsTraitItem>, PsiNode<RsTypeAlias>)>>,
    impls_from_nested_macros: OnceCell<Arc<ImplsByFingerprint>>,
    impls_filter: OnceCell<ImplsFilter>,
    ctx: OnceCell<RsInferenceContext<'db>>,
}

type ImplsByFingerprint = FxHashMap<TyFingerprint, Vec<Arc<RsCachedImplItem>>>;

/// The associated types involved in the `AsyncFn*` impls of function types.
struct AsyncFnAssocTypes {
    /// `AsyncFnOnce::Output`.
    output: PsiNode<RsTypeAlias>,
    /// `AsyncFnOnce::CallOnceFuture`.
    call_once_future: Option<PsiNode<RsTypeAlias>>,
    /// `AsyncFnMut::CallRefFuture`.
    call_ref_future: Option<PsiNode<RsTypeAlias>>,
    future_trait: PsiNode<RsTraitItem>,
    /// `Future::Output`.
    future_output: PsiNode<RsTypeAlias>,
}

/// The progress of the outermost trait selection in progress.
#[derive(Debug, Clone, Copy, Default)]
struct SelectionState {
    /// The number of uncached selections performed so far.
    steps: usize,
    /// Set when [`MAX_SELECTION_STEPS`] is exceeded; all further nested selections fail.
    exhausted: bool,
    /// The outermost index of [`ImplLookupData::selection_stack`] that a cycle was detected
    /// against. Results computed above it assumed the cycle fails and are only provisional.
    cycle_head: Option<usize>,
}

/// Pops the innermost entry of [`ImplLookupData::selection_stack`] when dropped, also when the
/// selection unwinds on cancellation.
struct SelectionStackGuard<'a>(&'a RefCell<Vec<TraitRef>>);

impl Drop for SelectionStackGuard<'_> {
    fn drop(&mut self) {
        self.0.borrow_mut().pop();
    }
}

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

/// `trait_` is the known item `item`.
fn is_item(item: Option<PsiNode<RsTraitItem>>, trait_: &PsiNode<RsTraitItem>) -> bool {
    item.as_ref() == Some(trait_)
}

/// The signature of a `TyFunctionBase` type: a function item, a function pointer or a closure.
fn fn_sig(ty: &Ty) -> Option<&FnSig> {
    match ty.kind() {
        TyKind::FunctionDef(it) => Some(&it.fn_sig),
        TyKind::FunctionPointer(it) => Some(&it.fn_sig),
        TyKind::Closure(it) => Some(&it.fn_sig),
        _ => None,
    }
}

fn self_subst(self_ty: Ty) -> Substitution {
    [(TyTypeParameter::self_(), self_ty)]
        .into_iter()
        .collect::<FxIndexMap<_, _>>()
        .to_type_subst()
}

/// The substitution of the trait and the associated type of `projection`, with `Self` bound to
/// the projected type.
fn projection_subst(projection: &TyProjection) -> Substitution {
    &(&projection.trait_.subst + &projection.target.subst) + &self_subst(projection.type_.clone())
}

/// The items in order of the first appearance, without duplicates.
fn distinct<T: Eq + Hash + Clone>(items: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut seen = FxHashSet::default();
    items
        .into_iter()
        .filter(|it| seen.insert(it.clone()))
        .collect()
}

/// A cheap conservative approximation of `combine_types(formal, actual)` that needs neither an
/// inference context nor normalization: `false` only if the types can't be unified whatever
/// the type parameters, projections and inference variables in them turn out to be.
fn may_unify_types(formal: &Ty, actual: &Ty) -> bool {
    let is_wildcard = |ty: &Ty| {
        matches!(
            ty.kind(),
            TyKind::Unknown
                | TyKind::Never
                | TyKind::TypeParameter(_)
                | TyKind::Projection(_)
                | TyKind::Infer(_)
                | TyKind::FreshInfer(_)
                | TyKind::Placeholder(_)
                | TyKind::Anon(_)
                | TyKind::TraitObject(_)
        )
    };
    if formal.ptr_eq(actual) || is_wildcard(formal) || is_wildcard(actual) {
        return true;
    }
    match (formal.kind(), actual.kind()) {
        (TyKind::Unit(_), TyKind::Unit(_))
        | (TyKind::Bool(_), TyKind::Bool(_))
        | (TyKind::Char(_), TyKind::Char(_))
        | (TyKind::Str(_), TyKind::Str(_)) => true,
        (TyKind::Integer(kind1, _), TyKind::Integer(kind2, _)) => kind1 == kind2,
        (TyKind::Float(kind1, _), TyKind::Float(kind2, _)) => kind1 == kind2,
        (TyKind::Adt(adt1), TyKind::Adt(adt2)) => {
            adt1.item == adt2.item
                && may_unify_all(&adt1.type_arguments, &adt2.type_arguments, may_unify_types)
                && may_unify_all(
                    &adt1.const_arguments,
                    &adt2.const_arguments,
                    may_unify_consts,
                )
        }
        (TyKind::Tuple(tuple1), TyKind::Tuple(tuple2)) => {
            tuple1.types.len() == tuple2.types.len()
                && may_unify_all(&tuple1.types, &tuple2.types, may_unify_types)
        }
        (TyKind::Array(array1), TyKind::Array(array2)) => {
            may_unify_types(&array1.base, &array2.base)
                && may_unify_consts(&array1.const_, &array2.const_)
        }
        (TyKind::Slice(slice1), TyKind::Slice(slice2)) => {
            may_unify_types(&slice1.element_type, &slice2.element_type)
        }
        (TyKind::Reference(ref1), TyKind::Reference(ref2)) => {
            ref1.mutability == ref2.mutability
                && may_unify_types(&ref1.referenced, &ref2.referenced)
        }
        (TyKind::Pointer(ptr1), TyKind::Pointer(ptr2)) => {
            ptr1.mutability == ptr2.mutability
                && may_unify_types(&ptr1.referenced, &ptr2.referenced)
        }
        (
            TyKind::FunctionDef(_) | TyKind::FunctionPointer(_) | TyKind::Closure(_),
            TyKind::FunctionDef(_) | TyKind::FunctionPointer(_) | TyKind::Closure(_),
        ) => true,
        _ => false,
    }
}

/// The const counterpart of [`may_unify_types`]: only two distinct evaluated values never unify.
fn may_unify_consts(formal: &Const, actual: &Const) -> bool {
    match (formal.kind(), actual.kind()) {
        (ConstKind::Value(_), ConstKind::Value(_)) => formal == actual,
        _ => true,
    }
}

fn may_unify_all<T>(formal: &[T], actual: &[T], may_unify: impl Fn(&T, &T) -> bool) -> bool {
    formal
        .iter()
        .zip(actual)
        .all(|(formal, actual)| may_unify(formal, actual))
}

/// [`may_unify_types`] for the values bound to the same parameters in both substitutions.
fn may_unify_substs(formal: &Substitution, actual: &Substitution) -> bool {
    formal
        .zip_type_values(actual)
        .iter()
        .all(|(formal, actual)| may_unify_types(formal, actual))
        && formal
            .zip_const_values(actual)
            .iter()
            .all(|(formal, actual)| may_unify_consts(formal, actual))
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
        let fn_traits = items.fn_traits(db).collect();
        let async_fn_traits = items.async_fn_traits(db).collect();
        let deref_trait_and_target = items.deref(db).and_then(|trait_| {
            let target = trait_.find_associated_type(db, "Target")?;
            Some((trait_, target))
        });
        ImplLookup(Rc::new(ImplLookupData {
            db,
            containing_crate,
            items,
            param_env,
            context,
            options,
            trait_selection_cache: RefCell::default(),
            selection_stack: RefCell::default(),
            selection_state: Cell::default(),
            find_impls_and_traits_cache: RefCell::default(),
            potential_impls_cache: RefCell::default(),
            index_cache: RsImplIndexAndTypeAliasCache::get_instance(db),
            impls_def_maps: OnceCell::new(),
            fn_traits,
            fn_once_output: OnceCell::new(),
            async_fn_traits,
            async_fn_assoc_types: OnceCell::new(),
            deref_trait_and_target,
            index_trait_and_output: OnceCell::new(),
            into_iterator_trait_and_output: OnceCell::new(),
            impls_from_nested_macros: OnceCell::new(),
            impls_filter: OnceCell::new(),
            ctx: OnceCell::new(),
        }))
    }

    /// The lookup for the location of `psi`: the param env is the one of the enclosing item.
    pub fn relative_to(db: &'db RoverDb, psi: &impl RsElement) -> ImplLookup<'db> {
        let parent_item = psi.context_or_self::<AnyRsItemElement>(db);
        let param_env = match &parent_item {
            Some(parent_item) => match AnyRsGenericDeclaration::from_psi_node(parent_item.psi()) {
                Some(generic_parent) => {
                    let ancestor = psi.contexts(db).with_previous().find(|(it, _)| {
                        matches!(
                            it.kind(),
                            SyntaxKind::WHERE_PRED | SyntaxKind::BOUND | SyntaxKind::IMPL_ITEM
                        )
                    });
                    let is_in_trait_bound_or_impl_signature =
                        ancestor.is_some_and(|(ancestor, came_from)| {
                            ancestor.kind() != SyntaxKind::IMPL_ITEM
                                || came_from.is_some_and(|it| {
                                    RsTraitRef::can_cast(it.raw_kind())
                                        || RsTypeReference::can_cast(it.raw_kind())
                                })
                        });
                    if is_in_trait_bound_or_impl_signature {
                        // Type parameter bounds have to be computed lazily here, otherwise
                        // computing them recurses infinitely.
                        ParamEnv::Lazy(LazyParamEnv::new(generic_parent))
                    } else {
                        ParamEnv::build_for(db, parent_item)
                    }
                }
                None => ParamEnv::build_for(db, parent_item),
            },
            None => ParamEnv::EMPTY,
        };
        ImplLookup::new(
            db,
            psi.containing_crate(db),
            psi.known_items(db),
            param_env,
            AnyRsElement::from_psi_node(psi.psi()),
            TypeInferenceOptions::default(),
        )
    }

    pub fn db(&self) -> &'db RoverDb {
        self.0.db
    }

    pub fn items(&self) -> &KnownItems {
        &self.0.items
    }

    /// The inference context used for trait selection.
    pub fn ctx(&self) -> &RsInferenceContext<'db> {
        self.0.ctx.get_or_init(|| {
            RsInferenceContext::new(self.0.db, Clone::clone(&self.0.items), self.0.options)
        })
    }

    fn fn_once_output(&self) -> Option<&PsiNode<RsTypeAlias>> {
        self.0
            .fn_once_output
            .get_or_init(|| {
                let db = self.0.db;
                self.0.items.fn_once(db)?.find_associated_type(db, "Output")
            })
            .as_ref()
    }

    fn async_fn_assoc_types(&self) -> Option<&AsyncFnAssocTypes> {
        self.0
            .async_fn_assoc_types
            .get_or_init(|| {
                let db = self.0.db;
                let items = &self.0.items;
                let async_fn_once = items.async_fn_once(db)?;
                let future_trait = items.future(db)?;
                Some(AsyncFnAssocTypes {
                    output: async_fn_once.find_associated_type(db, "Output")?,
                    call_once_future: async_fn_once.find_associated_type(db, "CallOnceFuture"),
                    call_ref_future: items
                        .async_fn_mut(db)
                        .and_then(|it| it.find_associated_type(db, "CallRefFuture")),
                    future_output: future_trait.find_associated_type(db, "Output")?,
                    future_trait,
                })
            })
            .as_ref()
    }

    /// The output of `ty` if it is an `impl Future<Output = T>` type, e.g. the return type of
    /// an `async fn` or an async closure.
    fn anon_future_output(&self, ty: &Ty) -> Option<Ty> {
        let TyKind::Anon(anon) = ty.kind() else {
            return None;
        };
        let assoc_types = self.async_fn_assoc_types()?;
        anon.traits
            .iter()
            .find(|it| it.element == assoc_types.future_trait)?
            .assoc
            .get(&assoc_types.future_output)
            .cloned()
    }

    fn index_trait_and_output(&self) -> Option<&(PsiNode<RsTraitItem>, PsiNode<RsTypeAlias>)> {
        self.0
            .index_trait_and_output
            .get_or_init(|| {
                let db = self.0.db;
                let trait_ = self.0.items.index(db)?;
                let output = trait_.find_associated_type(db, "Output")?;
                Some((trait_, output))
            })
            .as_ref()
    }

    #[allow(clippy::wrong_self_convention)]
    fn into_iterator_trait_and_output(
        &self,
    ) -> Option<&(PsiNode<RsTraitItem>, PsiNode<RsTypeAlias>)> {
        self.0
            .into_iterator_trait_and_output
            .get_or_init(|| {
                let db = self.0.db;
                let trait_ = self.0.items.into_iterator(db)?;
                let item = trait_.find_associated_type(db, "Item")?;
                Some((trait_, item))
            })
            .as_ref()
    }

    fn impls_from_nested_macros(&self) -> &ImplsByFingerprint {
        self.0.impls_from_nested_macros.get_or_init(|| {
            let db = self.0.db;
            let Some(context) = &self.0.context else {
                return Arc::default();
            };
            let ancestor_item = context
                .contexts(db)
                .with_previous()
                .filter(|(it, prev)| {
                    RsFunction::can_cast(it.raw_kind())
                        && prev
                            .as_ref()
                            .is_none_or(|prev| RsBlock::can_cast(prev.raw_kind()))
                        || it.kind() == SyntaxKind::FILE && it.is_inside_injection(db)
                })
                .last()
                .and_then(|(it, _)| AnyRsElement::from_psi_node(it));
            match ancestor_item {
                Some(ancestor_item) => impls_from_nested_macros(db, &ancestor_item),
                None => Arc::default(),
            }
        })
    }

    fn impls_filter(&self) -> &ImplsFilter {
        self.0.impls_filter.get_or_init(|| {
            let db = self.0.db;
            let context_path = match self
                .0
                .context
                .as_ref()
                .and_then(|it| it.inference_context_owner(db))
            {
                Some(AnyRsInferenceContextOwner::Path(path)) => path,
                _ => return ImplsFilter::AllowAll,
            };
            let ancestor_impl = context_path
                .contexts(db)
                .with_previous()
                .find_map(|(it, prev)| {
                    let impl_ = it.cast::<RsImplItem>()?;
                    let came_from_signature = match &prev {
                        Some(prev) => {
                            RsTraitRef::can_cast(prev.raw_kind())
                                || impl_
                                    .type_reference(db)
                                    .is_some_and(|it| it.node_key() == prev.node_key())
                        }
                        None => impl_.type_reference(db).is_none(),
                    };
                    came_from_signature.then_some(impl_)
                });
            let Some(ancestor_impl) = ancestor_impl else {
                return ImplsFilter::AllowAll;
            };
            let is_inside_trait_impl = ancestor_impl.trait_ref(db).is_some();
            ImplsFilter::ConstBodyInsideImplSignatureFilter {
                containing_crate: self.0.containing_crate.clone(),
                allow_inherent_impls: is_inside_trait_impl,
            }
        })
    }

    pub fn get_env_bound_transitively_for(
        &self,
        ty: &Ty,
    ) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        self.0.param_env.bounds_for(self.0.db, ty)
    }

    /// The impls and traits whose members are accessible on `ty`. Inherent impls come first.
    pub fn find_impls_and_traits(&self, ty: &Ty) -> Vec<TraitImplSource> {
        let key = self.freshen(ty);
        let cached = self
            .0
            .find_impls_and_traits_cache
            .borrow()
            .get(&key)
            .cloned();
        let cached = match cached {
            Some(cached) => cached,
            None => {
                let computed: Rc<[TraitImplSource]> = self.raw_find_impls_and_traits(ty).into();
                self.0
                    .find_impls_and_traits_cache
                    .borrow_mut()
                    .insert(key, computed.clone());
                computed
            }
        };

        let is_inherent_bounds = matches!(ty.kind(), TyKind::TypeParameter(_));
        let env_bounds = self
            .get_env_bound_transitively_for(ty)
            .into_iter()
            .map(|it| TraitImplSource::TraitBound {
                value: it.element,
                is_inherent: is_inherent_bounds,
            });
        if is_inherent_bounds {
            env_bounds.chain(cached.iter().cloned()).collect()
        } else {
            cached.iter().cloned().chain(env_bounds).collect()
        }
    }

    fn raw_find_impls_and_traits(&self, ty: &Ty) -> Vec<TraitImplSource> {
        let db = self.0.db;
        let items = &self.0.items;
        let mut impls_and_traits = Vec::new();
        let builtin_clone_copy = || {
            [items.clone(db), items.copy(db)]
                .into_iter()
                .flatten()
                .map(TraitImplSource::Builtin)
        };
        match ty.kind() {
            TyKind::TraitObject(trait_object) => {
                impls_and_traits.extend(
                    trait_object
                        .get_trait_bounds_transitively(db)
                        .into_iter()
                        .map(|it| TraitImplSource::Object(it.element)),
                );
                self.find_explicit_impls(ty, &mut |it| {
                    impls_and_traits.push(it.explicit_impl());
                    false
                });
            }
            TyKind::FunctionDef(_) | TyKind::FunctionPointer(_) | TyKind::Closure(_) => {
                self.find_explicit_impls(ty, &mut |it| {
                    impls_and_traits.push(it.explicit_impl());
                    false
                });
                impls_and_traits.extend(
                    self.0
                        .fn_traits
                        .iter()
                        .cloned()
                        .map(TraitImplSource::Object),
                );
                if fn_sig(ty).is_some_and(|sig| self.anon_future_output(&sig.ret_type).is_some()) {
                    impls_and_traits.extend(
                        self.0
                            .async_fn_traits
                            .iter()
                            .cloned()
                            .map(TraitImplSource::Object),
                    );
                }
                impls_and_traits.extend(builtin_clone_copy());
            }
            TyKind::Anon(anon) => {
                let mut seen = FxHashSet::default();
                impls_and_traits.extend(
                    anon.get_trait_bounds_transitively(db)
                        .into_iter()
                        .filter(|it| seen.insert(it.element.clone()))
                        .map(|it| TraitImplSource::Object(it.element)),
                );
                for it in self.find_blanket_impls().iter() {
                    if !it.is_negative_impl {
                        impls_and_traits.push(it.explicit_impl());
                    }
                }
            }
            TyKind::Projection(projection) => {
                let ctx = self.ctx();
                let subst = projection_subst(projection);
                let bounds = AnyRsGenericDeclaration::from(projection.trait_.element.clone())
                    .bounds(db)
                    .into_iter()
                    .filter(|it| {
                        ctx.probe(|| ctx.combine_types(&it.self_ty.substitute(&subst), ty))
                            .is_ok()
                    })
                    .flat_map(|it| it.trait_.get_flatten_hierarchy(db, None))
                    .map(|it| TraitImplSource::ProjectionBound(it.element));
                impls_and_traits.extend(distinct(bounds));
            }
            TyKind::Unknown => {}
            _ => {
                impls_and_traits.extend(
                    self.find_derived_traits(ty)
                        .into_iter()
                        .map(TraitImplSource::Derived),
                );
                self.find_explicit_impls(ty, &mut |it| {
                    impls_and_traits.push(it.explicit_impl());
                    false
                });
                if matches!(ty.kind(), TyKind::Tuple(_) | TyKind::Unit(_)) {
                    impls_and_traits.extend(builtin_clone_copy());
                }
            }
        }
        // Place inherent impls to the head of the list
        impls_and_traits.sort_by_key(|it| !it.is_inherent());
        test_assert(|| distinct(impls_and_traits.iter().cloned()).len() == impls_and_traits.len());
        impls_and_traits
    }

    fn find_derived_traits(&self, ty: &Ty) -> Vec<PsiNode<RsTraitItem>> {
        let db = self.0.db;
        let TyKind::Adt(adt) = ty.kind() else {
            return Vec::new();
        };
        adt.item
            .derived_traits(db)
            .into_iter()
            // Only std traits are selected because they are surely resolved correctly
            .filter(|it| it.is_known_derivable(db))
            .collect()
    }

    fn find_explicit_impls(
        &self,
        self_ty: &Ty,
        processor: &mut dyn FnMut(&Arc<RsCachedImplItem>) -> bool,
    ) -> bool {
        self.process_ty_fingerprints_with_aliases(self_ty, &mut |tyf| {
            self.find_explicit_impls_without_aliases(self_ty, tyf, processor)
        })
    }

    fn find_explicit_impls_without_aliases(
        &self,
        self_ty: &Ty,
        tyf: &TyFingerprint,
        processor: &mut dyn FnMut(&Arc<RsCachedImplItem>) -> bool,
    ) -> bool {
        let db = self.0.db;
        self.find_potential_impls(tyf).iter().any(|cached_impl| {
            if cached_impl.is_negative_impl {
                return false;
            }
            let Some((type_, generics, const_generics)) = cached_impl.type_and_generics(db) else {
                return false;
            };
            // The trait is checked after the types since an unresolved trait is a rare case
            let is_appropriate_impl =
                self.can_combine_types(self_ty, type_, generics, const_generics)
                    && (cached_impl.is_inherent() || cached_impl.implemented_trait(db).is_some());
            is_appropriate_impl && processor(cached_impl)
        })
    }

    fn process_ty_fingerprints_with_aliases(
        &self,
        self_ty: &Ty,
        processor: &mut dyn FnMut(&TyFingerprint) -> bool,
    ) -> bool {
        if let Some(fingerprint) = TyFingerprint::create_ty(self.0.db, self_ty) {
            if processor(&fingerprint) {
                return true;
            }
            let mut set = FxHashSet::default();
            set.insert(fingerprint.clone());
            let aliases = self.find_potential_aliases(&fingerprint);
            let result = aliases.iter().any(|name| {
                let alias_fingerprint = TyFingerprint::new(name.clone());
                set.insert(alias_fingerprint.clone()) && processor(&alias_fingerprint)
            });
            if result {
                return true;
            }
        }
        processor(&TyFingerprint::TYPE_PARAMETER_OR_MACRO_FINGERPRINT)
    }

    /// The def maps of the crate and of its transitive dependencies.
    fn impls_def_maps(&self) -> &[ImplsDefMap] {
        self.0
            .impls_def_maps
            .get_or_init(|| impls_def_maps(self.0.db, &self.0.containing_crate))
    }

    fn find_potential_impls(&self, tyf: &TyFingerprint) -> Rc<[Arc<RsCachedImplItem>]> {
        if let Some(impls) = self.0.potential_impls_cache.borrow().get(tyf) {
            return impls.clone();
        }
        let filter = self.impls_filter();
        // The impls of a doctest are both in its def map and collected as nested ones
        let mut seen = FxHashSet::default();
        let impls: Rc<[Arc<RsCachedImplItem>]> = self
            .0
            .index_cache
            .find_potential_impls(self.0.db, self.impls_def_maps(), tyf)
            .iter()
            .chain(
                self.impls_from_nested_macros()
                    .get(tyf)
                    .into_iter()
                    .flatten(),
            )
            .filter(|it| filter.can_process_impl(it) && seen.insert(it.impl_.clone()))
            .cloned()
            .collect();
        self.0
            .potential_impls_cache
            .borrow_mut()
            .insert(tyf.clone(), impls.clone());
        impls
    }

    fn find_potential_aliases(&self, tyf: &TyFingerprint) -> Arc<[smol_str::SmolStr]> {
        self.0.index_cache.find_potential_aliases(self.0.db, tyf)
    }

    fn can_combine_types(
        &self,
        ty1: &Ty,
        ty2: &Ty,
        generics_for_ty2: &[TyTypeParameter],
        const_generics_for_ty2: &[CtConstParameter],
    ) -> bool {
        // Common cases are handled early to avoid the heavier probe/substitute/combine
        if generics_for_ty2.len() < 5 {
            match ty2.kind() {
                TyKind::TypeParameter(param) if generics_for_ty2.contains(param) => return true,
                TyKind::Reference(reference) => {
                    if let TyKind::TypeParameter(param) = reference.referenced.kind()
                        && generics_for_ty2.contains(param)
                    {
                        return matches!(
                            ty1.kind(),
                            TyKind::Reference(it) if it.mutability == reference.mutability
                        );
                    }
                }
                _ => {}
            }
        }

        if !may_unify_types(ty2, ty1) {
            return false;
        }

        let ctx = self.ctx();
        let subst = Substitution::new(
            generics_for_ty2
                .iter()
                .map(|it| (it.clone(), ctx.type_var_for_param(it.clone())))
                .collect(),
            FxIndexMap::default(),
            const_generics_for_ty2
                .iter()
                .map(|it| (it.clone(), ctx.const_var_for_param(it.clone())))
                .collect(),
        );
        // TODO: take into account the lifetimes (?)
        ctx.probe(|| {
            let norm_ty2 = ctx
                .normalize_associated_types_in(self, &ty2.substitute(&subst), 0)
                .value;
            ctx.combine_types(&norm_ty2, ty1).is_ok()
        })
    }

    /// The impls for a generic type: `impl<T> Trait for T {}`.
    fn find_blanket_impls(&self) -> Rc<[Arc<RsCachedImplItem>]> {
        self.find_potential_impls(&TyFingerprint::TYPE_PARAMETER_OR_MACRO_FINGERPRINT)
    }

    /// Checks that the trait can be selected on any deref level of the self type, e.g. for
    /// `&&T` for `&&T`, `&T` and `T`.
    pub fn can_select_with_deref(&self, ref_: &TraitRef, recursion_depth: usize) -> bool {
        self.coercion_sequence(ref_.self_ty.clone())
            .any(|it| self.can_select(&TraitRef::new(it, ref_.trait_.clone()), recursion_depth))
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
        self.select_strict_without_confirm(ref_, recursion_depth)
            .and_then(|candidate| self.confirm_candidate(ref_, &candidate, recursion_depth))
    }

    fn select_strict_without_confirm(
        &self,
        ref_: &TraitRef,
        recursion_depth: usize,
    ) -> SelectionResult<SelectionCandidate> {
        let result = self.select_without_confirm(ref_, BoundConstness::NotConst, recursion_depth);
        let SelectionResult::Ok(candidate) = &result else {
            return result;
        };
        // TODO optimize it. Obligations may be already evaluated, so we don't need to
        //  re-evaluate them
        if !self.can_evaluate_obligations(ref_, candidate, recursion_depth) {
            return SelectionResult::Err;
        }
        result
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
        self.select_without_confirm(ref_, constness, recursion_depth)
            .and_then(|candidate| self.confirm_candidate(ref_, &candidate, recursion_depth))
    }

    fn select_without_confirm(
        &self,
        ref_: &TraitRef,
        constness: BoundConstness,
        recursion_depth: usize,
    ) -> SelectionResult<SelectionCandidate> {
        if recursion_depth > DEFAULT_RECURSION_LIMIT {
            TypeInferenceMarks::TRAIT_SELECTION_OVERFLOW.hit();
            return SelectionResult::Err;
        }
        test_assert(|| !self.ctx().has_resolvable_type_vars(ref_));

        // BACKCOMPAT rustc 1.61.0: there are `~const Drop` bounds in stdlib that must be
        // always satisfied in a non-const context. In newer rustc versions these bounds are
        // removed
        if constness == BoundConstness::ConstIfConst
            && is_item(self.0.items.drop(self.0.db), &ref_.trait_.element)
        {
            return SelectionResult::Ok(SelectionCandidate::ParamCandidate {
                bound: BoundElement::new(ref_.trait_.element.clone()),
            });
        }

        let key = self.freshen(ref_);
        if let Some(cached) = self.0.trait_selection_cache.borrow().get(&key) {
            return cached.clone();
        }

        let data = &*self.0;
        let index = data.selection_stack.borrow().len();
        // The trait ref is entered once more before the cycle is cut, so that a cycle through
        // the normalization of a projection is reported by the projection cache
        let cycle_start = {
            let stack = data.selection_stack.borrow();
            let mut occurrences = stack
                .iter()
                .enumerate()
                .filter(|(_, it)| **it == key)
                .map(|(index, _)| index);
            occurrences.next().filter(|_| occurrences.next().is_some())
        };
        if let Some(head) = cycle_start {
            // An inductive cycle: the trait ref holds only if it can be proven without
            // assuming itself. A cycle through inference variables can't be decided yet
            let mut state = data.selection_state.get();
            state.cycle_head = Some(state.cycle_head.map_or(head, |it| it.min(head)));
            data.selection_state.set(state);
            return if ref_.needs_infer() {
                SelectionResult::Ambiguous(Vec::new())
            } else {
                SelectionResult::Err
            };
        }

        let mut state = if index == 0 {
            SelectionState::default()
        } else {
            data.selection_state.get()
        };
        state.steps += 1;
        state.exhausted |= state.steps > MAX_SELECTION_STEPS;
        data.selection_state.set(state);
        if state.exhausted {
            TypeInferenceMarks::TRAIT_SELECTION_OVERFLOW.hit();
            return SelectionResult::Err;
        }
        check_canceled_current();

        data.selection_stack.borrow_mut().push(key.clone());
        let guard = SelectionStackGuard(&data.selection_stack);
        let result = self.select_candidate(ref_, recursion_depth);
        drop(guard);

        let mut state = data.selection_state.get();
        let is_provisional = state.cycle_head.is_some_and(|head| head < index);
        if !is_provisional {
            state.cycle_head = None;
            data.selection_state.set(state);
        }
        // Once the budget is exhausted, only the outermost result is final
        if !is_provisional && (!state.exhausted || index == 0) {
            data.trait_selection_cache
                .borrow_mut()
                .insert(key, result.clone());
        }
        result
    }

    fn select_candidate(
        &self,
        ref_: &TraitRef,
        recursion_depth: usize,
    ) -> SelectionResult<SelectionCandidate> {
        match ref_.self_ty.kind() {
            TyKind::Infer(TyInfer::TyVar(_)) => return SelectionResult::Ambiguous(Vec::new()),
            // This condition is related to `TyFingerprint` internals: a fingerprint can't be
            // created for `TyInfer::TyVar`, and `TyReference` is a single special case: it is
            // unwrapped during the fingerprint creation
            TyKind::Reference(it)
                if matches!(it.referenced.kind(), TyKind::Infer(TyInfer::TyVar(_))) =>
            {
                return SelectionResult::Ambiguous(Vec::new());
            }
            _ => {}
        }

        let candidate_set = self.assemble_candidates(ref_, recursion_depth);

        if candidate_set.ambiguous {
            return SelectionResult::Ambiguous(Vec::new());
        }
        let mut candidates = candidate_set
            .list
            .into_iter()
            .filter(|it| {
                !matches!(
                    it,
                    SelectionCandidate::ImplCandidate(ImplCandidate::ExplicitImpl(
                        ImplCandidateExplicitImpl {
                            is_negative_impl: true,
                            ..
                        }
                    ))
                )
            })
            .collect::<Vec<_>>();

        match candidates.len() {
            0 => return SelectionResult::Err,
            1 => return SelectionResult::Ok(candidates.pop().expect("invariant: one candidate")),
            _ => {}
        }

        let mut filtered = candidates
            .into_iter()
            .filter(|it| self.can_evaluate_obligations(ref_, it, recursion_depth))
            .collect::<Vec<_>>();

        match filtered.len() {
            0 => return SelectionResult::Err,
            1 => return SelectionResult::Ok(filtered.pop().expect("invariant: one candidate")),
            _ => {}
        }

        let mut i = 0;
        while i < filtered.len() {
            let is_dup = (0..filtered.len()).filter(|&it| it != i).any(|it| {
                self.candidate_should_be_dropped_in_favor_of(
                    &ref_.self_ty,
                    &filtered[i],
                    &filtered[it],
                )
            });
            if is_dup {
                filtered.swap_remove(i);
            } else {
                i += 1;
                if i > 1 {
                    return SelectionResult::Ambiguous(filtered);
                }
            }
        }
        if filtered.len() == 1 {
            SelectionResult::Ok(filtered.pop().expect("invariant: one candidate"))
        } else {
            SelectionResult::Ambiguous(filtered)
        }
    }

    /// Replaces the inference variables by fresh ones numbered in order of appearance, so that
    /// independent cache lookups treat `S<A, B, A>` and `S<B, A, B>` as the same.
    fn freshen<T: TypeFoldable>(&self, ty: &T) -> T {
        let mut ty_map: FxHashMap<TyInfer, Ty> = FxHashMap::default();
        let mut const_map: FxHashMap<CtInferVar, Const> = FxHashMap::default();
        let mut counter = 0u32;
        let mut next = || {
            let id = counter;
            counter += 1;
            id
        };
        let folded = ty.fold_ty_infer_with(|it| {
            ty_map
                .entry(it.clone())
                .or_insert_with(|| {
                    Ty::from(match it {
                        TyInfer::TyVar(_) => FreshTyInfer::TyVar(next()),
                        TyInfer::IntVar(_) => FreshTyInfer::IntVar(next()),
                        TyInfer::FloatVar(_) => FreshTyInfer::FloatVar(next()),
                    })
                })
                .clone()
        });
        folded.fold_ct_infer_with(|it| {
            const_map
                .entry(it.clone())
                .or_insert_with(|| Const::from(FreshCtInferVar { id: next() }))
                .clone()
        })
    }

    fn can_evaluate_obligations(
        &self,
        ref_: &TraitRef,
        candidate: &SelectionCandidate,
        recursion_depth: usize,
    ) -> bool {
        let ctx = self.ctx();
        ctx.probe(|| {
            let Some(selection) = self
                .confirm_candidate(ref_, candidate, recursion_depth)
                .ok()
            else {
                return false;
            };
            let fulfill = FulfillmentContext::new(false);
            fulfill.register_predicate_obligations(ctx, selection.nested_obligations);
            fulfill.select_until_error(ctx, self)
        })
    }

    // https://github.com/rust-lang/rust/blob/3a90bedb332d/compiler/rustc_trait_selection/src/traits/select/mod.rs#L1522
    fn candidate_should_be_dropped_in_favor_of(
        &self,
        self_ty: &Ty,
        victim: &SelectionCandidate,
        other: &SelectionCandidate,
    ) -> bool {
        use SelectionCandidate::*;

        if victim.is_equivalent_to(other) {
            return true;
        }
        let is_builtin_without_nested = |it: &SelectionCandidate| {
            matches!(
                it,
                BuiltinCandidate { has_nested: false } | ConstDestructCandidate
            )
        };
        // ClosureCandidate, GeneratorCandidate, BuiltinObjectCandidate and TraitAliasCandidate
        // are not supported; trait upcasting is a BuiltinUnsizeCandidate
        let is_non_param = |it: &SelectionCandidate| {
            matches!(
                it,
                ImplCandidate(_)
                    | FnPointerCandidate
                    | BuiltinUnsizeCandidate
                    | BuiltinCandidate { .. }
                    | ObjectCandidate
                    | ProjectionCandidate { .. }
            )
        };
        let is_impl_like = |it: &SelectionCandidate| {
            matches!(
                it,
                ImplCandidate(_)
                    | FnPointerCandidate
                    | BuiltinUnsizeCandidate
                    | BuiltinCandidate { .. }
            )
        };
        let is_object_or_projection =
            |it: &SelectionCandidate| matches!(it, ObjectCandidate | ProjectionCandidate { .. });

        if is_builtin_without_nested(other) {
            return true;
        }
        if is_builtin_without_nested(victim) {
            return false;
        }
        if let ParamCandidate { bound } = other
            && is_non_param(victim)
        {
            return TypeInferenceMarks::WINNOW_PARAM_CANDIDATE_WINS
                .hit_on_true(!(self_ty.is_global() && bound.is_global()));
        }
        if let ParamCandidate { bound } = victim
            && is_non_param(other)
        {
            return TypeInferenceMarks::WINNOW_PARAM_CANDIDATE_LOSES
                .hit_on_true(self_ty.is_global() && bound.is_global());
        }
        if is_object_or_projection(other) && is_impl_like(victim) {
            return TypeInferenceMarks::WINNOW_OBJECT_OR_PROJECTION_CANDIDATE_WINS
                .hit_on_true(true);
        }
        if is_impl_like(other) && is_object_or_projection(victim) {
            return false;
        }
        // Basic specialization
        if let (
            ImplCandidate(self::ImplCandidate::ExplicitImpl(victim)),
            ImplCandidate(self::ImplCandidate::ExplicitImpl(other)),
        ) = (victim, other)
            && matches!(victim.formal_self_ty.kind(), TyKind::TypeParameter(_))
            && !matches!(other.formal_self_ty.kind(), TyKind::TypeParameter(_))
            && self.impl_specializes(other, victim)
        {
            TypeInferenceMarks::WINNOW_SPECIALIZATION.hit();
            return true;
        }
        false
    }

    /// Whether the header of the impl `specific` is an instance of the header of `general`:
    /// `impl Tr<u8> for S` specializes `impl<T> Tr<u8> for T`, while `impl Tr<str> for S` does
    /// not specialize `impl<T: ?Sized> Tr<T> for T` (both only match `S: Tr<?U>` while `?U` is
    /// unknown, which is ambiguous).
    fn impl_specializes(
        &self,
        specific: &ImplCandidateExplicitImpl,
        general: &ImplCandidateExplicitImpl,
    ) -> bool {
        let db = self.0.db;
        let general_impl = RsCachedImplItem::for_impl(db, &general.impl_);
        let Some((_, generics, const_generics)) = general_impl.type_and_generics(db) else {
            return true;
        };
        let specific_trait_ref = TraitRef::new(
            specific.formal_self_ty.clone(),
            specific
                .formal_trait
                .substitute(&self_subst(specific.formal_self_ty.clone())),
        );
        let ctx = self.ctx();
        ctx.probe(|| {
            let (_, general_trait_ref, _) = prepare_subst_and_trait_ref_raw(
                ctx,
                self,
                generics,
                const_generics,
                &general.formal_self_ty,
                &general.formal_trait,
                0,
            );
            ctx.combine_trait_refs(&general_trait_ref, &specific_trait_ref)
        })
    }

    // https://github.com/rust-lang/rust/blob/3a90bedb332d/compiler/rustc_trait_selection/src/traits/select/candidate_assembly.rs#L242
    fn assemble_candidates(
        &self,
        ref_: &TraitRef,
        recursion_depth: usize,
    ) -> SelectionCandidateSet {
        let db = self.0.db;
        let items = &self.0.items;
        let mut candidates = SelectionCandidateSet::default();
        let trait_ = &ref_.trait_.element;
        if is_item(items.copy(db), trait_) {
            self.assemble_candidates_from_impls(ref_, &mut candidates, recursion_depth);
            self.assemble_builtin_bound_candidates(
                self.copy_clone_conditions(&ref_.self_ty),
                &mut candidates,
            );
        } else if is_item(items.sized(db), trait_) {
            self.assemble_builtin_bound_candidates(self.sized_conditions(ref_), &mut candidates);
        } else if is_item(items.unsize(db), trait_) {
            self.assemble_candidates_for_unsizing(ref_, &mut candidates);
        } else if is_item(items.destruct(db), trait_)
            || is_item(items.meta_sized(db), trait_)
            || is_item(items.pointee_sized(db), trait_)
        {
            candidates
                .list
                .push(SelectionCandidate::ConstDestructCandidate);
        } else {
            if is_item(items.clone(db), trait_) {
                self.assemble_builtin_bound_candidates(
                    self.copy_clone_conditions(&ref_.self_ty),
                    &mut candidates,
                );
            }
            self.assemble_fn_pointer_candidates(ref_, &mut candidates);
            self.assemble_candidates_from_impls(ref_, &mut candidates, recursion_depth);
            self.assemble_candidates_from_object_ty(ref_, &mut candidates);
        }

        self.assemble_candidates_from_projected_tys(ref_, &mut candidates);
        self.assemble_candidates_from_caller_bounds(ref_, &mut candidates);

        // Auto implementations have lower priority, so a default is only considered if there
        // is no other impl that can apply. Note that `candidates.list` also contains negative
        // impls like `impl !Sync for Foo {}`
        if candidates.list.is_empty() && trait_.is_auto(db) {
            self.assemble_candidates_from_auto_impls(ref_, &mut candidates);
        }

        candidates
    }

    fn assemble_builtin_bound_candidates(
        &self,
        conditions: BuiltinImplConditions,
        candidates: &mut SelectionCandidateSet,
    ) {
        match conditions {
            BuiltinImplConditions::Where(nested) => {
                candidates.list.push(SelectionCandidate::BuiltinCandidate {
                    has_nested: !nested.is_empty(),
                });
            }
            BuiltinImplConditions::None => {}
            BuiltinImplConditions::Ambiguous => candidates.ambiguous = true,
        }
    }

    // https://github.com/rust-lang/rust/blob/3a90bedb332d/compiler/rustc_trait_selection/src/traits/select/mod.rs#L1820
    fn copy_clone_conditions(&self, self_ty: &Ty) -> BuiltinImplConditions {
        match self_ty.kind() {
            TyKind::Infer(TyInfer::IntVar(_) | TyInfer::FloatVar(_))
            | TyKind::FunctionDef(_)
            | TyKind::FunctionPointer(_)
            | TyKind::Closure(_)
            | TyKind::Unknown
            | TyKind::Unit(_) => BuiltinImplConditions::Where(Vec::new()),
            // Implementations are provided in libcore
            TyKind::Integer(..)
            | TyKind::Float(..)
            | TyKind::Bool(_)
            | TyKind::Char(_)
            | TyKind::Pointer(_)
            | TyKind::Never
            | TyKind::Reference(_)
            | TyKind::Array(_) => BuiltinImplConditions::None,
            TyKind::Tuple(tuple) => BuiltinImplConditions::Where(tuple.types.clone()),
            _ => BuiltinImplConditions::None,
        }
    }

    fn sized_conditions(&self, ref_: &TraitRef) -> BuiltinImplConditions {
        let self_ty = &ref_.self_ty;
        match self_ty.kind() {
            TyKind::Infer(TyInfer::IntVar(_) | TyInfer::FloatVar(_))
            | TyKind::Integer(..)
            | TyKind::Float(..)
            | TyKind::Bool(_)
            | TyKind::FunctionDef(_)
            | TyKind::FunctionPointer(_)
            | TyKind::Closure(_)
            | TyKind::Pointer(_)
            | TyKind::Reference(_)
            | TyKind::Char(_)
            | TyKind::Array(_)
            | TyKind::Never
            | TyKind::Unit(_)
            | TyKind::Unknown => BuiltinImplConditions::Where(Vec::new()),
            TyKind::Str(_) | TyKind::Slice(_) | TyKind::TraitObject(_) => {
                BuiltinImplConditions::None
            }
            TyKind::Tuple(tuple) => {
                BuiltinImplConditions::Where(tuple.types.last().cloned().into_iter().collect())
            }
            TyKind::Adt(_) => {
                BuiltinImplConditions::Where(self_ty.struct_tail(self.0.db).into_iter().collect())
            }
            TyKind::Projection(_) | TyKind::TypeParameter(_) | TyKind::Anon(_) => {
                BuiltinImplConditions::None
            }
            TyKind::Infer(TyInfer::TyVar(_)) => BuiltinImplConditions::Ambiguous,
            _ => BuiltinImplConditions::None,
        }
    }

    fn assemble_fn_pointer_candidates(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
    ) {
        let matching = self
            .get_ty_function_impls(&ref_.self_ty)
            .into_iter()
            .filter(|be| self.is_matching_fn_impl(be, ref_))
            .count();
        candidates
            .list
            .extend((0..matching).map(|_| SelectionCandidate::FnPointerCandidate));
    }

    /// Whether `be`, one of [`ImplLookup::get_ty_function_impls`], can be the impl of `ref_`.
    fn is_matching_fn_impl(
        &self,
        be: &BoundElement<PsiNode<RsTraitItem>>,
        ref_: &TraitRef,
    ) -> bool {
        let ctx = self.ctx();
        be.element == ref_.trait_.element
            && ctx.probe(|| {
                ctx.combine_type_pairs(&be.subst.zip_type_values(&ref_.trait_.subst))
                    .is_ok()
                    && ctx
                        .combine_const_pairs(&be.subst.zip_const_values(&ref_.trait_.subst))
                        .is_ok()
            })
    }

    fn get_ty_function_impls(&self, ty: &Ty) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        let db = self.0.db;
        let Some(sig) = fn_sig(ty) else {
            return Vec::new();
        };
        let args = if sig.param_types.is_empty() {
            Ty::unit()
        } else {
            Ty::from(TyTuple::new(sig.param_types.clone()))
        };
        let mut assoc = FxIndexMap::default();
        if let Some(fn_once_output) = self.fn_once_output() {
            assoc.insert(fn_once_output.clone(), sig.ret_type.clone());
        }
        // Like in rustc, functions and closures returning futures implement `AsyncFn*`.
        let mut async_assoc = FxIndexMap::default();
        if let Some(assoc_types) = self.async_fn_assoc_types()
            && let Some(output) = self.anon_future_output(&sig.ret_type)
        {
            async_assoc.insert(assoc_types.output.clone(), output);
            for future in [&assoc_types.call_once_future, &assoc_types.call_ref_future]
                .into_iter()
                .flatten()
            {
                async_assoc.insert(future.clone(), sig.ret_type.clone());
            }
        }
        let async_fn_traits = if async_assoc.is_empty() {
            &[][..]
        } else {
            &self.0.async_fn_traits[..]
        };
        let bound = |trait_: &PsiNode<RsTraitItem>, assoc: &FxIndexMap<_, _>| {
            let bound = trait_.with_subst(db, std::slice::from_ref(&args));
            BoundElement::with_subst_and_assoc(bound.element, bound.subst, assoc.clone())
        };
        self.0
            .fn_traits
            .iter()
            .map(|it| bound(it, &assoc))
            .chain(async_fn_traits.iter().map(|it| bound(it, &async_assoc)))
            .chain(
                [self.0.items.clone(db), self.0.items.copy(db)]
                    .into_iter()
                    .flatten()
                    .map(BoundElement::new),
            )
            .collect()
    }

    fn assemble_candidates_from_object_ty(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
    ) {
        if let TyKind::TraitObject(trait_object) = ref_.self_ty.kind()
            && trait_object
                .get_trait_bounds_transitively(self.0.db)
                .iter()
                .any(|it| it.element == ref_.trait_.element)
        {
            candidates.list.push(SelectionCandidate::ObjectCandidate);
        }
    }

    fn assemble_candidates_from_projected_tys(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
    ) {
        let db = self.0.db;
        let ctx = self.ctx();
        let self_ty = &ref_.self_ty;
        if let TyKind::Projection(projection) = self_ty.kind() {
            let subst = projection_subst(projection);
            let bounds = AnyRsGenericDeclaration::from(projection.trait_.element.clone())
                .bounds(db)
                .into_iter()
                .filter(|it| {
                    ctx.probe(|| ctx.combine_types(&it.self_ty.substitute(&subst), self_ty))
                        .is_ok()
                })
                .flat_map(|it| it.trait_.get_flatten_hierarchy(db, None));
            for bound in distinct(bounds) {
                if ctx.probe(|| ctx.combine_bound_elements(&bound.substitute(&subst), &ref_.trait_))
                {
                    candidates
                        .list
                        .push(SelectionCandidate::ProjectionCandidate { bound });
                }
            }
        }
        if let TyKind::Anon(anon) = self_ty.kind()
            && anon
                .get_trait_bounds_transitively(db)
                .iter()
                .any(|it| it.element == ref_.trait_.element)
        {
            candidates.list.push(SelectionCandidate::ObjectCandidate);
        }
    }

    fn assemble_candidates_from_caller_bounds(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
    ) {
        let ctx = self.ctx();
        candidates.list.extend(
            self.get_env_bound_transitively_for(&ref_.self_ty)
                .into_iter()
                .filter(|it| ctx.probe(|| ctx.combine_bound_elements(it, &ref_.trait_)))
                .map(|bound| SelectionCandidate::ParamCandidate { bound }),
        );
    }

    fn assemble_candidates_from_impls(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
        recursion_depth: usize,
    ) {
        self.assemble_derived_candidates(ref_, candidates);
        self.process_candidates_from_impls(ref_, recursion_depth, &mut |it| {
            candidates.list.push(it);
            false
        });
    }

    fn process_candidates_from_impls(
        &self,
        ref_: &TraitRef,
        recursion_depth: usize,
        processor: &mut dyn FnMut(SelectionCandidate) -> bool,
    ) -> bool {
        self.process_ty_fingerprints_with_aliases(&ref_.self_ty, &mut |tyf| {
            self.assemble_impl_candidates_without_aliases(ref_, tyf, recursion_depth, processor)
        })
    }

    fn assemble_impl_candidates_without_aliases(
        &self,
        ref_: &TraitRef,
        tyf: &TyFingerprint,
        recursion_depth: usize,
        processor: &mut dyn FnMut(SelectionCandidate) -> bool,
    ) -> bool {
        self.find_potential_impls(tyf).iter().any(|it| {
            self.try_select_candidate(it, ref_, recursion_depth)
                .is_some_and(&mut *processor)
        })
    }

    fn try_select_candidate(
        &self,
        cached_impl: &RsCachedImplItem,
        ref_: &TraitRef,
        recursion_depth: usize,
    ) -> Option<SelectionCandidate> {
        let db = self.0.db;
        let formal_trait_ref = cached_impl.implemented_trait(db)?;
        if formal_trait_ref.element != ref_.trait_.element {
            return None;
        }
        let (formal_self_ty, generics, const_generics) = cached_impl.type_and_generics(db)?;
        // Normalizing the impl header can trigger nested selections, so the impls that
        // structurally can't match are rejected first
        if !may_unify_types(formal_self_ty, &ref_.self_ty)
            || !may_unify_substs(&formal_trait_ref.subst, &ref_.trait_.subst)
        {
            return None;
        }
        let ctx = self.ctx();
        let probe = ctx.probe(|| {
            let (_, impl_trait_ref, _) = prepare_subst_and_trait_ref_raw(
                ctx,
                self,
                generics,
                const_generics,
                formal_self_ty,
                &formal_trait_ref,
                recursion_depth + 1,
            );
            ctx.combine_trait_refs(&impl_trait_ref, ref_)
        });
        if !probe {
            return None;
        }
        Some(SelectionCandidate::ImplCandidate(
            ImplCandidate::ExplicitImpl(ImplCandidateExplicitImpl {
                impl_: cached_impl.impl_.clone(),
                formal_self_ty: formal_self_ty.clone(),
                formal_trait: formal_trait_ref,
                is_negative_impl: cached_impl.is_negative_impl,
            }),
        ))
    }

    fn assemble_derived_candidates(&self, ref_: &TraitRef, candidates: &mut SelectionCandidateSet) {
        let db = self.0.db;
        let ctx = self.ctx();
        let items = &self.0.items;
        let TyKind::Adt(adt) = ref_.self_ty.kind() else {
            return;
        };
        let derived = adt
            .item
            .derived_traits(db)
            .into_iter()
            // Only std traits are selected because they are surely resolved correctly
            .filter(|it| it.is_known_derivable(db))
            .filter(|it| *it == ref_.trait_.element)
            .filter(|it| {
                if is_item(items.partial_eq(db), it) || is_item(items.partial_ord(db), it) {
                    let actual_bound_trait = ref_
                        .trait_
                        .element
                        .with_subst(db, std::slice::from_ref(&ref_.self_ty));
                    ctx.probe(|| {
                        ctx.combine_trait_refs(
                            ref_,
                            &TraitRef::new(ref_.self_ty.clone(), actual_bound_trait),
                        )
                    })
                } else {
                    true
                }
            })
            .map(|item| SelectionCandidate::ImplCandidate(ImplCandidate::DerivedTrait { item }));
        candidates.list.extend(derived);
    }

    // Mirrors rustc's `assemble_candidates_for_unsizing`
    // https://github.com/rust-lang/rust/blob/97d48bec2d/compiler/rustc_trait_selection/src/traits/select/candidate_assembly.rs#L741
    fn assemble_candidates_for_unsizing(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
    ) {
        let db = self.0.db;
        let source = &ref_.self_ty;
        let target = ref_.trait_.single_param_value(db);
        match (source.kind(), target.kind()) {
            // Trait+Kx+'a -> Trait+Ky+'b (upcasts)
            (TyKind::TraitObject(_), TyKind::TraitObject(_)) => {
                candidates
                    .list
                    .push(SelectionCandidate::BuiltinUnsizeCandidate);
            }
            // `T` -> `Trait`
            (_, TyKind::TraitObject(_)) => {
                candidates
                    .list
                    .push(SelectionCandidate::BuiltinUnsizeCandidate);
            }
            (TyKind::Infer(TyInfer::TyVar(_)), _) | (_, TyKind::Infer(TyInfer::TyVar(_))) => {
                candidates.ambiguous = true;
            }
            // `[T; n]` -> `[T]`
            (TyKind::Array(_), TyKind::Slice(_)) => {
                candidates
                    .list
                    .push(SelectionCandidate::BuiltinUnsizeCandidate);
            }
            // `Struct<T>` -> `Struct<U>`
            (TyKind::Adt(source), TyKind::Adt(target))
                if source.item == target.item
                    && matches!(
                        &source.item,
                        crate::types::ty::AnyRsStructOrEnumItemElement::StructItem(it)
                            if it.struct_kind(db) == RsStructKind::Struct
                    ) =>
            {
                candidates
                    .list
                    .push(SelectionCandidate::BuiltinUnsizeCandidate);
            }
            // `(.., T)` -> `(.., U)`
            (TyKind::Tuple(source), TyKind::Tuple(target))
                if source.types.len() == target.types.len() =>
            {
                candidates
                    .list
                    .push(SelectionCandidate::BuiltinUnsizeCandidate);
            }
            _ => {}
        }
    }

    fn assemble_candidates_from_auto_impls(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
    ) {
        // For now, any type is considered to be `Sync + Send`
        // TODO implement auto trait logic
        candidates.list.push(SelectionCandidate::ParamCandidate {
            bound: BoundElement::new(ref_.trait_.element.clone()),
        });
    }

    // https://github.com/rust-lang/rust/blob/3a90bedb332d/compiler/rustc_trait_selection/src/traits/select/confirmation.rs#L40
    fn confirm_candidate(
        &self,
        ref_: &TraitRef,
        candidate: &SelectionCandidate,
        recursion_depth: usize,
    ) -> SelectionResult<Selection> {
        match candidate {
            SelectionCandidate::BuiltinCandidate { has_nested } => SelectionResult::Ok(
                self.confirm_builtin_candidate(ref_, recursion_depth, *has_nested),
            ),
            SelectionCandidate::ParamCandidate { bound } => {
                SelectionResult::Ok(self.confirm_param_candidate(ref_, bound))
            }
            SelectionCandidate::ImplCandidate(candidate) => {
                SelectionResult::Ok(self.confirm_impl_candidate(ref_, candidate, recursion_depth))
            }
            SelectionCandidate::ProjectionCandidate { bound } => {
                SelectionResult::Ok(self.confirm_projection_candidate(ref_, bound))
            }
            SelectionCandidate::ObjectCandidate => {
                SelectionResult::Ok(self.confirm_object_candidate(ref_))
            }
            SelectionCandidate::BuiltinUnsizeCandidate => {
                self.confirm_builtin_unsize_candidate(ref_, recursion_depth)
            }
            SelectionCandidate::FnPointerCandidate => {
                SelectionResult::Ok(self.confirm_fn_pointer_candidate(ref_))
            }
            SelectionCandidate::ConstDestructCandidate => SelectionResult::Ok(Selection::new(
                ref_.trait_.element.clone().into(),
                Vec::new(),
                Substitution::empty(),
            )),
        }
    }

    fn confirm_builtin_candidate(
        &self,
        ref_: &TraitRef,
        recursion_depth: usize,
        has_nested: bool,
    ) -> Selection {
        let db = self.0.db;
        let items = &self.0.items;
        let trait_ = &ref_.trait_.element;
        let obligations = if has_nested {
            let conditions = if is_item(items.copy(db), trait_) || is_item(items.clone(db), trait_)
            {
                self.copy_clone_conditions(&ref_.self_ty)
            } else if is_item(items.sized(db), trait_) {
                self.sized_conditions(ref_)
            } else {
                tracing::error!("unexpected builtin trait {trait_:?}");
                BuiltinImplConditions::None
            };
            match conditions {
                BuiltinImplConditions::Where(nested) => {
                    self.collect_predicates_for_types(recursion_depth + 1, trait_, &nested)
                }
                _ => {
                    tracing::error!(
                        "obligation {ref_:?} had matched a builtin impl but now doesn't"
                    );
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        };
        Selection::new(trait_.clone().into(), obligations, Substitution::empty())
    }

    fn collect_predicates_for_types(
        &self,
        recursion_depth: usize,
        trait_: &PsiNode<RsTraitItem>,
        types: &[Ty],
    ) -> Vec<Obligation> {
        let db = self.0.db;
        let ctx = self.ctx();
        types
            .iter()
            .flat_map(|it| {
                let normalized = ctx.normalize_associated_types_in(self, it, recursion_depth);
                let mut obligations = normalized.obligations;
                obligations.push(Obligation::new(
                    recursion_depth,
                    Predicate::trait_(TraitRef::new(normalized.value, trait_.with_subst(db, &[]))),
                ));
                obligations
            })
            .collect()
    }

    fn confirm_param_candidate(
        &self,
        ref_: &TraitRef,
        bound: &BoundElement<PsiNode<RsTraitItem>>,
    ) -> Selection {
        test_assert(|| !bound.contains_ty_of_class(|it| matches!(it.kind(), TyKind::Infer(_))));
        self.ctx().combine_bound_elements(bound, &ref_.trait_);
        Selection::new(
            bound.element.clone().into(),
            Vec::new(),
            Substitution::empty(),
        )
    }

    fn confirm_impl_candidate(
        &self,
        ref_: &TraitRef,
        candidate: &ImplCandidate,
        recursion_depth: usize,
    ) -> Selection {
        let candidate = match candidate {
            ImplCandidate::DerivedTrait { item } => {
                return self.confirm_derived_candidate(ref_, item, recursion_depth);
            }
            ImplCandidate::ExplicitImpl(candidate) => candidate,
        };
        let db = self.0.db;
        let ctx = self.ctx();
        let is_infer = |it: &Ty| matches!(it.kind(), TyKind::Infer(_));
        test_assert(|| !candidate.formal_self_ty.contains_ty_of_class(is_infer));
        test_assert(|| !candidate.formal_trait.contains_ty_of_class(is_infer));
        let (subst, prepared_ref, type_obligations) =
            candidate.prepare_subst_and_trait_ref_with_lookup(db, ctx, self, recursion_depth + 1);
        ctx.combine_trait_refs(ref_, &prepared_ref);
        // Type vars are pre-resolved to simplify caching of already inferred obligations on
        // fulfillment
        let candidate_subst =
            &ctx.resolve_type_vars_if_possible(&subst) + &self_subst(ref_.self_ty.clone());
        let impl_ = AnyRsGenericDeclaration::from(candidate.impl_.clone());
        let mut obligations = type_obligations;
        obligations.extend(ctx.instantiate_bounds(
            self,
            &impl_.predicates(db),
            &candidate_subst,
            recursion_depth + 1,
        ));
        Selection::new(candidate.impl_.clone().into(), obligations, candidate_subst)
    }

    fn confirm_derived_candidate(
        &self,
        ref_: &TraitRef,
        item: &PsiNode<RsTraitItem>,
        recursion_depth: usize,
    ) -> Selection {
        let db = self.0.db;
        let items = &self.0.items;
        // `TyAdt` is guaranteed by `assemble_candidates`
        let TyKind::Adt(self_ty) = ref_.self_ty.kind() else {
            tracing::error!("derived candidate for a non-ADT type {:?}", ref_.self_ty);
            return Selection::new(item.clone().into(), Vec::new(), Substitution::empty());
        };
        // For `#[derive(Clone)] struct S<T>(T);` the obligation `T: Clone` is added
        let obligations = self_ty
            .type_arguments
            .iter()
            .map(|it| {
                Obligation::new(
                    recursion_depth + 1,
                    Predicate::trait_(TraitRef::new(it.clone(), BoundElement::new(item.clone()))),
                )
            })
            .collect();
        let trait_ = &ref_.trait_.element;
        if is_item(items.partial_eq(db), trait_) || is_item(items.partial_ord(db), trait_) {
            let actual_bound_trait = trait_.with_subst(db, std::slice::from_ref(&ref_.self_ty));
            self.ctx().combine_trait_refs(
                ref_,
                &TraitRef::new(ref_.self_ty.clone(), actual_bound_trait),
            );
        }
        Selection::new(item.clone().into(), obligations, Substitution::empty())
    }

    fn confirm_projection_candidate(
        &self,
        ref_: &TraitRef,
        bound: &BoundElement<PsiNode<RsTraitItem>>,
    ) -> Selection {
        if let TyKind::Projection(projection) = ref_.self_ty.kind() {
            let subst = projection_subst(projection);
            self.ctx().combine_trait_refs(
                ref_,
                &TraitRef::new(ref_.self_ty.clone(), bound.substitute(&subst)),
            );
        } else {
            tracing::error!(
                "projection candidate for a non-projection type {:?}",
                ref_.self_ty
            );
        }
        Selection::new(
            ref_.trait_.element.clone().into(),
            Vec::new(),
            Substitution::empty(),
        )
    }

    fn confirm_object_candidate(&self, ref_: &TraitRef) -> Selection {
        let db = self.0.db;
        let traits = match ref_.self_ty.kind() {
            TyKind::TraitObject(it) => it.get_trait_bounds_transitively(db),
            TyKind::Anon(it) => it.get_trait_bounds_transitively(db),
            _ => Vec::new(),
        };
        // Already checked in `assemble_candidates_from_object_ty`
        let Some(be) = traits
            .into_iter()
            .find(|it| it.element == ref_.trait_.element)
        else {
            tracing::error!("corrupted trait selection of {ref_:?}");
            return Selection::new(
                ref_.trait_.element.clone().into(),
                Vec::new(),
                Substitution::empty(),
            );
        };
        self.ctx().combine_bound_elements(&be, &ref_.trait_);
        Selection::new(be.element.into(), Vec::new(), Substitution::empty())
    }

    // Mirrors rustc's `confirm_builtin_unsize_candidate`
    // https://github.com/rust-lang/rust/blob/97d48bec2d/compiler/rustc_trait_selection/src/traits/select/confirmation.rs#L865
    fn confirm_builtin_unsize_candidate(
        &self,
        ref_: &TraitRef,
        recursion_depth: usize,
    ) -> SelectionResult<Selection> {
        let db = self.0.db;
        let ctx = self.ctx();
        let unsize_trait = &ref_.trait_.element;
        let Some(unsize_type_param) = type_param_single(db, unsize_trait) else {
            return SelectionResult::Err;
        };
        let source = ctx.shallow_resolve(&ref_.self_ty);
        let Some(target) = ref_.trait_.subst.get_ty_type_parameter(&unsize_type_param) else {
            return SelectionResult::Err;
        };
        let target = ctx.shallow_resolve(target);
        let ok_selection = |nested_obligations: Vec<Obligation>| {
            Selection::new(
                unsize_trait.clone().into(),
                nested_obligations,
                [(unsize_type_param.clone(), target.clone())]
                    .into_iter()
                    .collect::<FxIndexMap<_, _>>()
                    .to_type_subst(),
            )
        };
        let unsize_obligation = |source: Ty, target: Ty| {
            Obligation::new(
                recursion_depth + 1,
                Predicate::trait_(TraitRef::new(
                    source,
                    unsize_trait.with_subst(db, std::slice::from_ref(&target)),
                )),
            )
        };
        match (source.kind(), target.kind()) {
            // `Trait+Kx+'a` -> `SuperTrait+Ky+'b` (upcasts)
            (TyKind::TraitObject(source_object), TyKind::TraitObject(target_object)) => {
                if self.can_upcast_trait_object(source_object, target_object) {
                    TypeInferenceMarks::UNSIZE_TO_TRAIT_OBJECT.hit();
                    return SelectionResult::Ok(ok_selection(Vec::new()));
                }
            }
            // `T` -> `Trait`
            (_, TyKind::TraitObject(_)) => {
                // TODO implement unsizing. Currently always allowed
                TypeInferenceMarks::UNSIZE_TO_TRAIT_OBJECT.hit();
                return SelectionResult::Ok(ok_selection(Vec::new()));
            }
            // `[T; n]` -> `[T]`
            (TyKind::Array(source), TyKind::Slice(target_slice)) => {
                if ctx
                    .combine_types(&target_slice.element_type, &source.base)
                    .is_ok()
                {
                    TypeInferenceMarks::UNSIZE_ARRAY_TO_SLICE.hit();
                    return SelectionResult::Ok(ok_selection(Vec::new()));
                }
            }
            // `Struct<T>` -> `Struct<U>`
            (TyKind::Adt(source_adt), TyKind::Adt(target_adt)) => {
                // Guaranteed by `assemble_candidates`
                let crate::types::ty::AnyRsStructOrEnumItemElement::StructItem(struct_) =
                    &source_adt.item
                else {
                    return SelectionResult::Err;
                };
                if source_adt.item != target_adt.item {
                    return SelectionResult::Err;
                }
                let fields = struct_.fields(db);
                let Some(last_field) = fields.last() else {
                    return SelectionResult::Err;
                };
                let Some(last_field_type) = last_field.type_reference(db).map(|it| it.raw_type(db))
                else {
                    return SelectionResult::Err;
                };
                let mut unsizing_params = FxHashSet::default();
                // TODO consider const params
                last_field_type.visit_type_parameters(|ty| {
                    unsizing_params.insert(ty.clone());
                    false
                });
                for field in &fields {
                    if field == last_field {
                        break;
                    }
                    let Some(field_type) = field.type_reference(db).map(|it| it.raw_type(db))
                    else {
                        continue;
                    };
                    field_type.visit_type_parameters(|ty| {
                        unsizing_params.remove(ty);
                        false
                    });
                }
                if unsizing_params.is_empty() {
                    return SelectionResult::Err;
                }

                let source_subst = source_adt.type_parameter_values(db);
                let target_subst = target_adt.type_parameter_values(db);

                // Check that the source struct with the target's unsizing parameters is equal
                // to the target.
                let subst = source_subst.map_type_values(|key, value| {
                    if unsizing_params.contains(key) {
                        target_subst
                            .get_ty_type_parameter(key)
                            .cloned()
                            .unwrap_or_else(Ty::unknown)
                    } else {
                        value.clone()
                    }
                });
                let new_struct = source_adt.item.declared_type(db).substitute(&subst);
                if ctx.combine_types(&target, &new_struct).is_err() {
                    return SelectionResult::Err;
                }

                // Extract `TailField<T>` and `TailField<U>` from `Struct<T>` and `Struct<U>`.
                let source_tail = last_field_type.substitute(&source_subst);
                let target_tail = last_field_type.substitute(&target_subst);

                // Construct the nested `TailField<T>: Unsize<TailField<U>>` predicate.
                let nested = unsize_obligation(source_tail, target_tail);
                TypeInferenceMarks::UNSIZE_STRUCT.hit();
                return SelectionResult::Ok(ok_selection(vec![nested]));
            }
            // `(.., T)` -> `(.., U)`
            (TyKind::Tuple(source_tuple), TyKind::Tuple(target_tuple)) => {
                let (Some(source_last), Some(target_last)) =
                    (source_tuple.types.last(), target_tuple.types.last())
                else {
                    return SelectionResult::Err;
                };
                // Check that the source tuple with the target's last element is equal to the
                // target
                let mut new_types = source_tuple.types[..source_tuple.types.len() - 1].to_vec();
                new_types.push(target_last.clone());
                let new_tuple = Ty::from(TyTuple::new(new_types));
                if ctx.combine_types(&target, &new_tuple).is_err() {
                    return SelectionResult::Err;
                }
                // Construct the nested `T: Unsize<U>` predicate.
                let nested = unsize_obligation(source_last.clone(), target_last.clone());
                TypeInferenceMarks::UNSIZE_TUPLE.hit();
                return SelectionResult::Ok(ok_selection(vec![nested]));
            }
            _ => {}
        }
        SelectionResult::Err
    }

    /// Every bound of `target` (the principal trait and the auto traits) must be a transitive
    /// supertrait of a bound of `source` with the same generic arguments and associated types.
    fn can_upcast_trait_object(&self, source: &TyTraitObject, target: &TyTraitObject) -> bool {
        if source.has_unresolved_bound || target.has_unresolved_bound {
            return true;
        }
        let ctx = self.ctx();
        let source_bounds = source.get_trait_bounds_transitively(self.0.db);
        ctx.commit_if_not_null(|| {
            target
                .traits
                .iter()
                .all(|target_bound| {
                    source_bounds
                        .iter()
                        .filter(|it| it.element == target_bound.element)
                        .any(|source_bound| {
                            ctx.commit_if_not_null(|| {
                                ctx.combine_bound_elements(source_bound, target_bound)
                                    .then_some(())
                            })
                            .is_some()
                        })
                })
                .then_some(())
        })
        .is_some()
    }

    fn confirm_fn_pointer_candidate(&self, ref_: &TraitRef) -> Selection {
        let self_subst = self_subst(ref_.self_ty.clone());
        let Some(impl_) = self
            .get_ty_function_impls(&ref_.self_ty)
            .into_iter()
            .find(|be| self.is_matching_fn_impl(be, ref_))
        else {
            tracing::error!("no function impl matches {ref_:?}");
            return Selection::new(ref_.trait_.element.clone().into(), Vec::new(), self_subst);
        };
        self.ctx().combine_bound_elements(&impl_, &ref_.trait_);
        Selection::new(impl_.element.into(), Vec::new(), self_subst)
    }

    /// The autoderef sequence of `base_ty`.
    pub fn coercion_sequence(&self, base_ty: Ty) -> Autoderef<'_, 'db> {
        Autoderef::new(self, self.ctx(), base_ty)
    }

    pub fn deref(&self, ty: &Ty) -> Option<TyWithObligations<Ty>> {
        match ty.kind() {
            TyKind::Reference(it) => Some(TyWithObligations::new(it.referenced.clone())),
            TyKind::Pointer(it) => Some(TyWithObligations::new(it.referenced.clone())),
            _ => self.find_deref_target(ty),
        }
    }

    fn find_deref_target(&self, ty: &Ty) -> Option<TyWithObligations<Ty>> {
        let trait_and_target = self.0.deref_trait_and_target.as_ref()?;
        self.select_projection_trait_and_output(trait_and_target, ty, &[])
            .ok()
            .flatten()
    }

    pub fn find_iterator_item_type(&self, ty: &Ty) -> Option<TyWithObligations<Ty>> {
        let trait_and_output = self.into_iterator_trait_and_output()?;
        self.select_projection_trait_and_output(trait_and_output, ty, &[])
            .ok()
            .flatten()
    }

    pub fn find_index_output_type(
        &self,
        container_type: &Ty,
        index_type: &Ty,
    ) -> Option<TyWithObligations<Ty>> {
        let trait_and_output = self.index_trait_and_output()?;
        self.select_projection_trait_and_output(
            trait_and_output,
            container_type,
            std::slice::from_ref(index_type),
        )
        .ok()
        .flatten()
    }

    pub fn find_arithmetic_binary_expr_output_type(
        &self,
        lhs_type: &Ty,
        rhs_type: &Ty,
        op: ArithmeticOp,
    ) -> Option<TyWithObligations<Ty>> {
        let db = self.0.db;
        let trait_ = op.find_trait(db, &self.0.items)?;
        let assoc_type = trait_.find_associated_type(db, "Output")?;
        let projection = TyProjection::value_of_with_trait(
            db,
            lhs_type.clone(),
            trait_.with_subst(db, std::slice::from_ref(rhs_type)),
            assoc_type.with_subst(db, &[]),
        );
        Some(
            self.ctx()
                .normalize_associated_types_in(self, &Ty::from(projection), 0),
        )
    }

    fn select_projection_trait_and_output(
        &self,
        trait_and_output: &(PsiNode<RsTraitItem>, PsiNode<RsTypeAlias>),
        self_ty: &Ty,
        subst: &[Ty],
    ) -> SelectionResult<Option<TyWithObligations<Ty>>> {
        let db = self.0.db;
        let (trait_, assoc_type) = trait_and_output;
        self.select_projection(
            &TraitRef::new(self_ty.clone(), trait_.with_subst(db, subst)),
            &assoc_type.with_subst(db, &[]),
            0,
        )
    }

    pub fn select_projection(
        &self,
        ref_: &TraitRef,
        assoc_type: &BoundElement<PsiNode<RsTypeAlias>>,
        recursion_depth: usize,
    ) -> SelectionResult<Option<TyWithObligations<Ty>>> {
        self.select(ref_, recursion_depth)
            .map(|selection| self.project_selection(ref_, selection, assoc_type, recursion_depth))
    }

    /// The normalized value of `assoc_type` in `selection`, with the nested obligations of the
    /// selection.
    fn project_selection(
        &self,
        ref_: &TraitRef,
        selection: Selection,
        assoc_type: &BoundElement<PsiNode<RsTypeAlias>>,
        recursion_depth: usize,
    ) -> Option<TyWithObligations<Ty>> {
        let ty = self.lookup_associated_type(&ref_.self_ty, &selection, assoc_type)?;
        Some(
            self.ctx()
                .normalize_associated_types_in(self, &ty, recursion_depth + 1)
                .with_obligations(selection.nested_obligations),
        )
    }

    pub fn select_projection_ty_projection(
        &self,
        projection_ty: &TyProjection,
        recursion_depth: usize,
    ) -> SelectionResult<Option<TyWithObligations<Ty>>> {
        self.select_projection(
            &projection_ty.trait_ref(),
            &projection_ty.target,
            recursion_depth,
        )
    }

    pub fn select_projection_strict(
        &self,
        ref_: &TraitRef,
        assoc_type: &BoundElement<PsiNode<RsTypeAlias>>,
        recursion_depth: usize,
    ) -> SelectionResult<Option<TyWithObligations<Ty>>> {
        self.select_strict(ref_, recursion_depth)
            .map(|selection| self.project_selection(ref_, selection, assoc_type, recursion_depth))
    }

    pub fn select_projection_strict_with_deref(
        &self,
        ref_: &TraitRef,
        assoc_type: &BoundElement<PsiNode<RsTypeAlias>>,
        recursion_depth: usize,
    ) -> SelectionResult<Option<TyWithObligations<Ty>>> {
        self.coercion_sequence(ref_.self_ty.clone())
            .map(|it| {
                self.select_projection_strict(
                    &TraitRef::new(it, ref_.trait_.clone()),
                    assoc_type,
                    recursion_depth,
                )
            })
            .find(SelectionResult::is_ok)
            .unwrap_or(SelectionResult::Err)
    }

    /// The values of all associated types of the trait (including the ones of its super
    /// traits) for the self type of `ref_`, if the trait is implemented.
    pub fn select_all_projections_strict(
        &self,
        ref_: &TraitRef,
    ) -> Option<FxIndexMap<PsiNode<RsTypeAlias>, Ty>> {
        let db = self.0.db;
        let ctx = self.ctx();
        ctx.probe(|| {
            let selection = self.select(ref_, 0).ok()?;
            let assoc_values = ref_
                .trait_
                .element
                .associated_types_transitively(db)
                .into_iter()
                .map(|assoc_type| {
                    let value = self
                        .lookup_associated_type(
                            &ref_.self_ty,
                            &selection,
                            &BoundElement::new(assoc_type.clone()),
                        )
                        .map(|it| {
                            ctx.normalize_associated_types_in(self, &it, 0)
                                .with_obligations(selection.nested_obligations.clone())
                        })
                        .unwrap_or_else(|| TyWithObligations::new(Ty::unknown()));
                    (assoc_type, value)
                })
                .collect::<FxIndexMap<_, _>>();
            let fulfill = FulfillmentContext::new(false);
            for value in assoc_values.values() {
                fulfill.register_predicate_obligations(ctx, value.obligations.clone());
            }

            fulfill.select_until_error(ctx, self).then(|| {
                assoc_values
                    .into_iter()
                    .map(|(key, value)| (key, ctx.resolve_type_vars_if_possible(&value.value)))
                    .collect()
            })
        })
    }

    fn lookup_associated_type(
        &self,
        self_ty: &Ty,
        res: &Selection,
        assoc_type: &BoundElement<PsiNode<RsTypeAlias>>,
    ) -> Option<Ty> {
        let db = self.0.db;
        if matches!(res.impl_, AnyRsTraitOrImpl::ImplItem(_)) {
            return self.lookup_assoc_type_in_selection(res, assoc_type);
        }
        match self_ty.kind() {
            TyKind::TypeParameter(_) => self.lookup_assoc_type_in_bounds(
                &self.get_env_bound_transitively_for(self_ty),
                &res.impl_,
                assoc_type,
            ),
            TyKind::TraitObject(trait_object) => self.lookup_assoc_type_in_bounds(
                &trait_object.get_trait_bounds_transitively(db),
                &res.impl_,
                assoc_type,
            ),
            _ => self
                .lookup_assoc_type_in_selection(res, assoc_type)
                .or_else(|| {
                    self.lookup_assoc_type_in_bounds(
                        &self.get_ty_function_impls(self_ty),
                        &res.impl_,
                        assoc_type,
                    )
                })
                .or_else(|| match self_ty.kind() {
                    TyKind::Anon(anon) => self.lookup_assoc_type_in_bounds(
                        &anon.get_trait_bounds_transitively(db),
                        &res.impl_,
                        assoc_type,
                    ),
                    _ => None,
                }),
        }
    }

    fn lookup_assoc_type_in_selection(
        &self,
        selection: &Selection,
        assoc_def: &BoundElement<PsiNode<RsTypeAlias>>,
    ) -> Option<Ty> {
        let db = self.0.db;
        let assoc_def_name = assoc_def.element.name(db);
        let assoc_impl = selection
            .impl_
            .associated_types_transitively(db)
            .into_iter()
            .find(|it| it.name(db) == assoc_def_name)?;
        let subst = self.subst_from_trait_to_impl(assoc_def, &assoc_impl);
        let ty = assoc_impl.type_reference(db)?.raw_type(db);
        Some(ty.substitute(&(&selection.subst + &subst)))
    }

    fn subst_from_trait_to_impl(
        &self,
        bound_assoc_def: &BoundElement<PsiNode<RsTypeAlias>>,
        assoc_impl: &PsiNode<RsTypeAlias>,
    ) -> Substitution {
        let db = self.0.db;
        let assoc_def = &bound_assoc_def.element;

        let type_subst = assoc_def
            .type_parameters(db)
            .iter()
            .map(|it| TyTypeParameter::named(db, it))
            .zip(
                assoc_impl
                    .type_parameters(db)
                    .iter()
                    .map(|it| TyTypeParameter::named(db, it)),
            )
            .collect::<FxHashMap<_, _>>();

        let const_subst = assoc_def
            .const_parameters(db)
            .iter()
            .map(|it| CtConstParameter::new(db, it))
            .zip(
                assoc_impl
                    .const_parameters(db)
                    .iter()
                    .map(|it| CtConstParameter::new(db, it)),
            )
            .collect::<FxHashMap<_, _>>();

        bound_assoc_def
            .subst
            .map_type_keys(|key, _| type_subst.get(key).unwrap_or(key).clone())
            .map_const_keys(|key, _| const_subst.get(key).unwrap_or(key).clone())
    }

    fn lookup_assoc_type_in_bounds(
        &self,
        bounds: &[BoundElement<PsiNode<RsTraitItem>>],
        trait_: &AnyRsTraitOrImpl,
        assoc_type: &BoundElement<PsiNode<RsTypeAlias>>,
    ) -> Option<Ty> {
        bounds
            .iter()
            .find(|it| it.element.node_key() == trait_.node_key())?
            .assoc
            .get(&assoc_type.element)
            .map(|it| it.substitute(&assoc_type.subst))
    }

    fn select_overloaded_op(
        &self,
        lhs_type: &Ty,
        rhs_type: &Ty,
        op: AnyOverloadableBinaryOperator,
    ) -> SelectionResult<Selection> {
        let db = self.0.db;
        let Some(trait_) = op.find_trait(db, &self.0.items) else {
            return SelectionResult::Err;
        };
        self.select(
            &TraitRef::new(
                lhs_type.clone(),
                trait_.with_subst(db, std::slice::from_ref(rhs_type)),
            ),
            0,
        )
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
    /// pointer type built from the `Fn*` trait implemented for `ty`. Calling a value whose type
    /// only implements an `AsyncFn*` trait returns `impl Future<Output = AsyncFnOnce::Output>`.
    pub fn as_ty_function(&self, ty: &Ty) -> Option<TyWithObligations<Ty>> {
        if fn_sig(ty).is_some() {
            return Some(with_obligations(ty.clone(), Vec::new()));
        }
        let ctx = self.ctx();
        let input_arg_var = TyInfer::ty_var(None);
        let select_call = |traits: &[PsiNode<RsTraitItem>], output: &PsiNode<RsTypeAlias>| {
            traits.iter().find_map(|trait_| {
                ctx.commit_if_not_null(|| {
                    self.select_projection_trait_and_output(
                        &(trait_.clone(), output.clone()),
                        ty,
                        std::slice::from_ref(&input_arg_var),
                    )
                    .ok()
                    .flatten()
                })
            })
        };
        let fn_ok = self
            .fn_once_output()
            .and_then(|output| select_call(&self.0.fn_traits, output));
        let ok = match fn_ok {
            Some(ok) => ok,
            None => {
                let output = &self.async_fn_assoc_types()?.output;
                let ok = select_call(&self.0.async_fn_traits, output)?;
                let future = self.0.items.make_future(self.0.db, ok.value);
                with_obligations(future, ok.obligations)
            }
        };
        let param_types = match ctx.shallow_resolve(&input_arg_var).kind() {
            TyKind::Tuple(tuple) => tuple.types.clone(),
            _ => Vec::new(),
        };
        Some(with_obligations(
            Ty::from(TyFunctionPointer::new(FnSig::new(
                param_types,
                ok.value,
                Unsafety::Normal,
            ))),
            ok.obligations,
        ))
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
        let db = self.0.db;
        let unknown = || TyWithObligations::new(Ty::unknown());
        let Some(future_trait) = self
            .0
            .items
            .into_future(db)
            .or_else(|| self.0.items.future(db))
        else {
            return unknown();
        };
        let Some(output_type) = future_trait
            .find_associated_type(db, "Output")
            .map(|it| it.with_subst(db, &[]))
        else {
            return unknown();
        };
        let trait_ref = TraitRef::new(ty.clone(), future_trait.with_subst(db, &[]));
        let selection = if strict {
            self.select_projection_strict(&trait_ref, &output_type, 0)
        } else {
            self.select_projection(&trait_ref, &output_type, 0)
        };
        selection.ok().flatten().unwrap_or_else(unknown)
    }

    /// All types are treated as sized if the `Sized` trait is not found. This suppresses
    /// error noise in the case of the toolchain misconfiguration.
    pub fn is_sized(&self, ty: &Ty) -> bool {
        self.is_trait_implemented(ty, self.0.items.sized(self.0.db), &[]) != ThreeValuedLogic::False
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
        let Some(trait_) = trait_ else {
            return ThreeValuedLogic::Unknown;
        };
        let trait_ref = TraitRef::new(ty.clone(), trait_.with_subst(self.0.db, subst));
        ThreeValuedLogic::from_boolean(self.can_select(&trait_ref, 0))
    }

    fn as_function_type(&self, bound: &BoundElement<PsiNode<RsTraitItem>>) -> Option<Ty> {
        let is_async = self.0.async_fn_traits.contains(&bound.element);
        let output_param = if is_async {
            &self.async_fn_assoc_types()?.output
        } else {
            self.fn_once_output()?
        };
        let param = type_param_single(self.0.db, &bound.element)?;
        let argument_types = match bound.subst.get_ty_type_parameter(&param).map(Ty::kind) {
            Some(TyKind::Tuple(tuple)) => tuple.types.clone(),
            _ => Vec::new(),
        };
        let output_type = bound
            .assoc
            .get(output_param)
            .cloned()
            .unwrap_or_else(Ty::unit);
        let output_type = if is_async {
            self.0.items.make_future(self.0.db, output_type)
        } else {
            output_type
        };
        Some(Ty::from(TyFunctionPointer::new(FnSig::new(
            argument_types,
            output_type,
            Unsafety::Normal,
        ))))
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
#[allow(clippy::enum_variant_names)]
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
        match (self, other) {
            (
                SelectionCandidate::ParamCandidate { bound },
                SelectionCandidate::ParamCandidate { bound: other },
            )
            | (
                SelectionCandidate::ProjectionCandidate { bound },
                SelectionCandidate::ProjectionCandidate { bound: other },
            ) => bound.is_equivalent_to(other),
            (SelectionCandidate::ParamCandidate { .. }, _)
            | (SelectionCandidate::ProjectionCandidate { .. }, _) => false,
            (
                SelectionCandidate::ImplCandidate(ImplCandidate::ExplicitImpl(it)),
                SelectionCandidate::ImplCandidate(ImplCandidate::ExplicitImpl(other)),
            ) => it.impl_ == other.impl_,
            (SelectionCandidate::ImplCandidate(ImplCandidate::ExplicitImpl(_)), _) => false,
            _ => self == other,
        }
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
    /// Associated types are normalized with the lookup relative to the impl; inside trait
    /// selection the lookup owning `ctx` is used instead.
    pub fn prepare_subst_and_trait_ref(
        &self,
        db: &RoverDb,
        ctx: &RsInferenceContext<'_>,
        recursion_depth: usize,
    ) -> (Substitution, TraitRef, Vec<Obligation>) {
        let lookup = ImplLookup::relative_to(ctx.db, &self.impl_);
        self.prepare_subst_and_trait_ref_with_lookup(db, ctx, &lookup, recursion_depth)
    }

    fn prepare_subst_and_trait_ref_with_lookup<'db>(
        &self,
        db: &RoverDb,
        ctx: &RsInferenceContext<'db>,
        lookup: &ImplLookup<'db>,
        recursion_depth: usize,
    ) -> (Substitution, TraitRef, Vec<Obligation>) {
        let impl_ = AnyRsGenericDeclaration::from(self.impl_.clone());
        prepare_subst_and_trait_ref_raw(
            ctx,
            lookup,
            &impl_.generics(db),
            &impl_.const_generics(db),
            &self.formal_self_ty,
            &self.formal_trait,
            recursion_depth,
        )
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

fn prepare_subst_and_trait_ref_raw<'db>(
    ctx: &RsInferenceContext<'db>,
    lookup: &ImplLookup<'db>,
    type_generics: &[TyTypeParameter],
    const_generics: &[CtConstParameter],
    formal_self_ty: &Ty,
    formal_trait: &BoundElement<PsiNode<RsTraitItem>>,
    recursion_depth: usize,
) -> (Substitution, TraitRef, Vec<Obligation>) {
    let subst = Substitution::new(
        type_generics
            .iter()
            .map(|it| (it.clone(), ctx.type_var_for_param(it.clone())))
            .collect(),
        FxIndexMap::default(),
        const_generics
            .iter()
            .map(|it| (it.clone(), ctx.const_var_for_param(it.clone())))
            .collect(),
    );
    let subst_self_ty = formal_self_ty.substitute(&subst);
    let bound_subst = formal_trait
        .substitute(&subst)
        .substitute(&self_subst(subst_self_ty.clone()))
        .subst;
    let raw_impl_trait_ref = TraitRef::new(
        subst_self_ty,
        BoundElement::with_subst(formal_trait.element.clone(), bound_subst),
    );
    let normalized =
        ctx.normalize_associated_types_in(lookup, &raw_impl_trait_ref, recursion_depth);
    (subst, normalized.value, normalized.obligations)
}

fn with_obligations<T>(value: T, obligations: Vec<Obligation>) -> TyWithObligations<T> {
    TyWithObligations { value, obligations }
}

/// The impls expanded from macro calls in the function (or injected file) `element`. Impls
/// expanded from macro calls inside function bodies are not indexed, so they have to be
/// collected manually to be taken into account during type inference.
fn impls_from_nested_macros(db: &RoverDb, element: &AnyRsElement) -> Arc<ImplsByFingerprint> {
    let deps = match element.cast::<PsiNode<RsFunction>>() {
        Some(function) => {
            use crate::psi::ext::RsInferenceContextOwnerExt;
            function.create_cached_result(db, ()).1
        }
        None => Deps::PSI_ANY,
    };
    db.cached(
        CacheKey::new(IMPLS_FROM_NESTED_MACROS, element.node_key()),
        deps,
        || Arc::new(do_get_impls_from_nested_macros(db, element)),
    )
}

fn do_get_impls_from_nested_macros(db: &RoverDb, element: &AnyRsElement) -> ImplsByFingerprint {
    let body: PsiNode<RsNode> = if let Some(function) = element.cast::<PsiNode<RsFunction>>() {
        let Some(block) = function.block(db) else {
            return ImplsByFingerprint::default();
        };
        block.upcast()
    } else if element.kind() == SyntaxKind::FILE {
        element.psi()
    } else {
        tracing::error!("unexpected element type: {element:?}");
        return ImplsByFingerprint::default();
    };

    let mut macro_calls = Vec::new();
    let mut impls = Vec::new();

    let collect_top_level_impls = element.is_inside_injection(db);
    collect_nested_macro_calls_and_impls(
        db,
        &body,
        &mut macro_calls,
        collect_top_level_impls.then_some(&mut impls),
    );

    while let Some(macro_call) = macro_calls.pop() {
        // Optimization: skip hardcoded special macros
        if let AnyRsPossibleMacroCall::MacroCall(call) = &macro_call
            && call.syntax_node(db).macro_argument().is_none()
            && call
                .resolve_to_macro(db)
                .is_some_and(|def| def.containing_crate(db).origin() == PackageOrigin::Stdlib)
        {
            continue;
        }

        let Some(expansion) = macro_call.expansion(db) else {
            continue;
        };
        for expanded_element in expansion.elements() {
            collect_nested_macro_calls_and_impls(
                db,
                &expanded_element,
                &mut macro_calls,
                Some(&mut impls),
            );
        }
    }

    let mut impl_map = ImplsByFingerprint::default();
    for impl_ in impls {
        let Some(type_ref) = impl_.type_reference(db) else {
            continue;
        };
        let type_parameter_names = impl_
            .type_parameters(db)
            .iter()
            .filter_map(|it| it.name(db))
            .collect::<Vec<SmolStr>>();
        for tyf in TyFingerprint::create_rs_type_reference(db, &type_ref, &type_parameter_names) {
            impl_map
                .entry(tyf)
                .or_default()
                .push(RsCachedImplItem::for_impl(db, &impl_));
        }
    }
    impl_map
}

fn collect_nested_macro_calls_and_impls(
    db: &RoverDb,
    root: &impl PsiElement,
    macro_calls: &mut Vec<AnyRsPossibleMacroCall>,
    mut impls: Option<&mut Vec<PsiNode<RsImplItem>>>,
) {
    use crate::psi::ext::{PsiElementExt, RsAttrProcMacroOwner};

    let possible_macro_calls_or_impls =
        root.descendants_of_type_or_self::<AnyRsAttrProcMacroOwner>(db);
    for possible_macro_call in possible_macro_calls_or_impls {
        match possible_macro_call.proc_macro_attribute_with_derives(db) {
            Some(ProcMacroAttribute::Attr { attr, .. }) => {
                macro_calls.push(AnyRsPossibleMacroCall::MetaItem(attr));
            }
            Some(ProcMacroAttribute::Derive { derives }) => {
                macro_calls.extend(derives.into_iter().map(AnyRsPossibleMacroCall::MetaItem));
            }
            None => match possible_macro_call {
                AnyRsAttrProcMacroOwner::MacroCall(call) => {
                    macro_calls.push(AnyRsPossibleMacroCall::MacroCall(call));
                }
                AnyRsAttrProcMacroOwner::ImplItem(impl_) => {
                    if let Some(impls) = impls.as_deref_mut() {
                        impls.push(impl_);
                    }
                }
                _ => {}
            },
        }
    }
}
