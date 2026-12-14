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
    RsFunctionExt, RsGenericDeclaration, RsGenericDeclarationExt, RsImplItemExt, RsMacroCallExt,
    RsMembersExt, RsNamedElement, RsPathExt, RsPolyboundExt, RsPossibleMacroCallExt,
    RsReferenceElement, RsStructItemExt, RsStructKind, RsStructOrEnumItemElementExt,
    RsTraitItemBoundElementExt, RsTraitItemExt, RsTraitOrImpl, RsTraitRefExt,
    RsTypeDeclarationElement, RsTypeParameterExt, RsTypeReferenceExt,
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

mod assemble;
mod confirm;
mod impls;
mod param_env;
mod projection;
mod select;

pub use self::param_env::{LazyParamEnv, ParamEnv, SimpleParamEnv};
pub use self::select::{
    ImplCandidate, ImplCandidateExplicitImpl, Selection, SelectionCandidate, SelectionResult,
};

use self::assemble::BuiltinImplConditions;
use self::impls::{impls_from_nested_macros, may_unify_substs, may_unify_types};
use self::select::prepare_subst_and_trait_ref_raw;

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
            TraitImplSource::ExplicitImpl(cached_impl) => {
                current_cached_impl(db, cached_impl).implemented_trait(db)
            }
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
            TraitImplSource::ExplicitImpl(cached_impl) => current_cached_impl(db, cached_impl)
                .type_and_generics(db)
                .map(|(type_, _, _)| type_.clone()),
            _ => None,
        }
    }
}

/// The cached impl of the impl of `cached_impl` in the current version of the project. A
/// source outlives its cached impl when a type inference result holding it is moved to the
/// reparsed tree of an edited file: the trait and the self type the cached impl computed
/// lazily may be nodes the edit moved. (The members are only read from the sources ImplLookup
/// has just found, whose cached impls are current.)
fn current_cached_impl(db: &RoverDb, cached_impl: &Arc<RsCachedImplItem>) -> Arc<RsCachedImplItem> {
    cached_impl.impl_.cached_impl_item(db)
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
}
