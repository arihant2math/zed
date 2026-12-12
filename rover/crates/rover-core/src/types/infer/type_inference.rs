//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/infer/TypeInference.kt

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Instant;

use rover_base::openapiext::testmark::Testmark;
use rover_base::stdext::recursion_guard;
use rover_db::RoverDb;
use rover_db::cache::{CacheKey, CacheNs};
use rover_db::relocate::{Relocate, TreeRelocation};
use rover_syntax::generated::nodes::{
    RsAssocTypeBinding, RsBinaryExpr, RsDefaultParameterValue, RsDotExpr, RsEnumItem, RsExpr,
    RsFieldLookup, RsFunction, RsImplItem, RsIndexExpr, RsMethodCall, RsNamedFieldDecl,
    RsParenExpr, RsPat, RsPatBinding, RsPatField, RsPath, RsPathExpr, RsPolybound, RsTraitItem,
    RsTupleFieldDecl, RsTypeParamBounds, RsUnaryExpr, RsValueParameter,
};
use rover_syntax::red::TreeOrigin;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::psi::element::{
    AnyRsElement, AnyRsInferenceContextOwner, AnyRsItemElement, FromPsiNode, PsiElement, PsiNode,
    RsElement, RsNode,
};
use crate::psi::ext::*;
use crate::psi::rs_code_fragment::RsCodeFragment;
use crate::psi::rs_psi_manager::rust_structure_or_any_psi_modification_tracker;
use crate::resolve::impl_lookup::{ParamEnv, SelectionResult, TraitImplSource};
use crate::resolve::ref_::{
    MethodResolveVariant, path_psi_subst, resolve_assoc_type_binding, resolve_path_raw,
};
use crate::resolve::scope_entry::ScopeEntry;
use crate::resolve::{
    AnyScopeEntry, AssocItemScopeEntry, ImplLookup, KnownItems, KnownItemsRsElementExt,
    RsCachedImplItem,
};
use crate::types::bound_element::BoundElement;
use crate::types::consts::const_::{
    AssignmentOp, BinaryOperator, Const, ConstKind, CtConstParameter, CtInferVar,
};
use crate::types::extensions::{ExtensionsPsiElementExt, ExtensionsRsTypeReferenceExt};
use crate::types::infer::autoderef::{AutoderefExt, AutoderefStep};
use crate::types::infer::fold::FoldExt;
use crate::types::infer::fulfillment::{BoundConstness, FulfillmentContext, Obligation, Predicate};
use crate::types::infer::projection_cache::{ProjectionCache, ProjectionCacheEntry};
use crate::types::infer::type_inference_walker::RsTypeInferenceWalker;
use crate::types::infer::unify::UnificationTable;
use crate::types::regions::region::Region;
use crate::types::rs_psi_substitution::Value;
use crate::types::substitution::{FxIndexMap, Substitution, TypeSubstExt};
use crate::types::trait_ref::TraitRef;
use crate::types::ty::{
    AutoBorrowMutability, FloatVar, FnSig, IntVar, Mutability, Ty, TyFloat, TyFunctionPointer,
    TyInfer, TyInteger, TyKind, TyPointer, TyProjection, TyReference, TyTypeParameter, TyVar,
    TypeFoldable, TypeFolder, TypeVisitable, TypeVisitor, Unsafety,
};
use crate::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind};
use crate::utils::snapshot::{CombinedSnapshot, Snapshot};

const PREDICATES_KEY: CacheNs = CacheNs::new("PREDICATES_KEY");

pub fn infer_types_in(
    db: &RoverDb,
    element: &AnyRsInferenceContextOwner,
) -> Arc<RsInferenceResult> {
    Arc::new(infer_types_in_with_options(db, element, TypeInferenceOptions::default()).1)
}

/// Infers the types in `element`. Returns the lookup that owns the inference context (see
/// [`ImplLookup::ctx`]) together with the result.
pub fn infer_types_in_with_options<'db>(
    db: &'db RoverDb,
    element: &AnyRsInferenceContextOwner,
    options: TypeInferenceOptions,
) -> (ImplLookup<'db>, RsInferenceResult) {
    let items = KnownItemsRsElementExt::known_items(element, db);
    let param_env = match AnyRsItemElement::from_psi_node(element.psi()) {
        Some(item) => ParamEnv::build_for(db, &item),
        None => ParamEnv::EMPTY,
    };
    let lookup = ImplLookup::new(
        db,
        element.containing_crate(db),
        items,
        param_env,
        Some(AnyRsElement::from(element.clone())),
        options,
    );
    let result = recursion_guard(element.clone(), || lookup.ctx().infer(&lookup, element))
        .unwrap_or_else(RsInferenceResult::empty);
    (lookup, result)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TypeInferenceOptions {
    /// If `true`, fills [`FulfillmentContext::root_nodes`] and
    /// [`FulfillmentContext::parent_to_children`], so that they can be used later.
    pub trace_obligations: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Adjustment {
    pub target: Ty,
    pub kind: AdjustmentKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AdjustmentKind {
    NeverToAny,
    /// `overloaded` is `Some` if dereference has been done using `Deref`/`DerefMut` trait.
    Deref {
        overloaded: Option<Mutability>,
    },
    /// The target is a [`TyReference`].
    BorrowReference {
        region: Region,
        mutability: AutoBorrowMutability,
    },
    /// The target is a [`TyPointer`].
    BorrowPointer {
        mutability: Mutability,
    },
    /// The target is a [`TyFunctionPointer`].
    ClosureFnPointer,
    /// The target is a [`TyFunctionPointer`].
    ReifyFnPointer,
    /// The target is a [`TyFunctionPointer`].
    UnsafeFnPointer,
    /// The target is a [`TyPointer`].
    MutToConstPointer,
    Unsize,
}

impl Adjustment {
    pub fn never_to_any(target: Ty) -> Adjustment {
        Adjustment {
            target,
            kind: AdjustmentKind::NeverToAny,
        }
    }

    pub fn deref(target: Ty, overloaded: Option<Mutability>) -> Adjustment {
        Adjustment {
            target,
            kind: AdjustmentKind::Deref { overloaded },
        }
    }

    pub fn borrow_reference(target: TyReference) -> Adjustment {
        let mutability = match target.mutability {
            // TODO two-phase borrows
            Mutability::Mutable => AutoBorrowMutability::Mutable {
                allow_two_phase_borrow: false,
            },
            Mutability::Immutable => AutoBorrowMutability::Immutable,
        };
        Adjustment {
            kind: AdjustmentKind::BorrowReference {
                region: target.region.clone(),
                mutability,
            },
            target: Ty::from(target),
        }
    }

    pub fn borrow_pointer(target: TyPointer) -> Adjustment {
        Adjustment {
            kind: AdjustmentKind::BorrowPointer {
                mutability: target.mutability,
            },
            target: Ty::from(target),
        }
    }

    pub fn closure_fn_pointer(target: TyFunctionPointer) -> Adjustment {
        Adjustment {
            target: Ty::from(target),
            kind: AdjustmentKind::ClosureFnPointer,
        }
    }

    pub fn reify_fn_pointer(target: TyFunctionPointer) -> Adjustment {
        Adjustment {
            target: Ty::from(target),
            kind: AdjustmentKind::ReifyFnPointer,
        }
    }

    pub fn unsafe_fn_pointer(target: TyFunctionPointer) -> Adjustment {
        Adjustment {
            target: Ty::from(target),
            kind: AdjustmentKind::UnsafeFnPointer,
        }
    }

    pub fn mut_to_const_pointer(target: TyPointer) -> Adjustment {
        Adjustment {
            target: Ty::from(target),
            kind: AdjustmentKind::MutToConstPointer,
        }
    }

    pub fn unsize(target: Ty) -> Adjustment {
        Adjustment {
            target,
            kind: AdjustmentKind::Unsize,
        }
    }
}

impl TypeVisitable for Adjustment {
    fn super_visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        self.target.visit_with(visitor)
    }
}

impl TypeFoldable for Adjustment {
    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> Adjustment {
        let target = self.target.fold_with(folder);
        let kind = match (&self.kind, target.kind()) {
            (AdjustmentKind::BorrowReference { .. }, TyKind::Reference(it)) => {
                return Adjustment::borrow_reference(it.clone());
            }
            (AdjustmentKind::BorrowPointer { .. }, TyKind::Pointer(it)) => {
                AdjustmentKind::BorrowPointer {
                    mutability: it.mutability,
                }
            }
            (kind, _) => kind.clone(),
        };
        Adjustment { target, kind }
    }
}

/// The expression as an element, the key of the adjustments and overloaded operators.
fn expr_element(expr: &PsiNode<RsExpr>) -> AnyRsElement {
    AnyRsElement::from_psi_node(expr.upcast())
        .expect("invariant: every expression is an AnyRsElement")
}

/// Read access to the results of type inference, implemented by the immutable
/// [`RsInferenceResult`] and by the [`RsInferenceContext`] being filled.
pub trait RsInferenceData {
    fn get_expr_adjustments(&self, expr: &AnyRsElement) -> Vec<Adjustment>;

    fn get_expr_type(&self, expr: &PsiNode<RsExpr>) -> Ty;

    fn get_expected_expr_type(&self, expr: &PsiNode<RsExpr>) -> ExpectedType;

    fn get_pat_type(&self, pat: &PsiNode<RsPat>) -> Ty;

    fn get_pat_field_type(&self, pat_field: &PsiNode<RsPatField>) -> Ty;

    fn get_resolved_path(&self, expr: &PsiNode<RsPathExpr>) -> Vec<ResolvedPath>;

    fn is_overloaded_operator(&self, expr: &PsiNode<RsExpr>) -> bool;

    fn get_binding_type(&self, db: &RoverDb, binding: &PsiNode<RsPatBinding>) -> Ty {
        let Some(parent) = binding.parent(db) else {
            return Ty::unknown();
        };
        if let Some(pat) = parent.cast::<RsPat>() {
            self.get_pat_type(&pat)
        } else if let Some(pat_field) = parent.cast::<RsPatField>() {
            self.get_pat_field_type(&pat_field)
        } else {
            Ty::unknown()
        }
    }

    fn get_expr_type_adjusted(&self, expr: &PsiNode<RsExpr>) -> Ty {
        let element = expr_element(expr);
        match self.get_expr_adjustments(&element).last() {
            Some(adjustment) => adjustment.target.clone(),
            None => self.get_expr_type(expr),
        }
    }
}

/// [`RsInferenceResult`] is an immutable per-function map from expressions to their types.
pub struct RsInferenceResult {
    pub expr_types: FxHashMap<PsiNode<RsExpr>, Ty>,
    pub pat_types: FxHashMap<PsiNode<RsPat>, Ty>,
    pub pat_field_types: FxHashMap<PsiNode<RsPatField>, Ty>,
    expected_expr_types: FxHashMap<PsiNode<RsExpr>, ExpectedType>,
    resolved_paths: FxHashMap<PsiNode<RsPathExpr>, Vec<ResolvedPath>>,
    resolved_methods: FxHashMap<PsiNode<RsMethodCall>, InferredMethodCallInfo>,
    resolved_fields: FxHashMap<PsiNode<RsFieldLookup>, Vec<AnyRsElement>>,
    adjustments: FxHashMap<AnyRsElement, Vec<Adjustment>>,
    overloaded_operators: FxHashSet<AnyRsElement>,
    pub diagnostics: Vec<RsDiagnostic>,
    timestamp: Instant,
}

impl RsInferenceResult {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        expr_types: FxHashMap<PsiNode<RsExpr>, Ty>,
        pat_types: FxHashMap<PsiNode<RsPat>, Ty>,
        pat_field_types: FxHashMap<PsiNode<RsPatField>, Ty>,
        expected_expr_types: FxHashMap<PsiNode<RsExpr>, ExpectedType>,
        resolved_paths: FxHashMap<PsiNode<RsPathExpr>, Vec<ResolvedPath>>,
        resolved_methods: FxHashMap<PsiNode<RsMethodCall>, InferredMethodCallInfo>,
        resolved_fields: FxHashMap<PsiNode<RsFieldLookup>, Vec<AnyRsElement>>,
        adjustments: FxHashMap<AnyRsElement, Vec<Adjustment>>,
        overloaded_operators: FxHashSet<AnyRsElement>,
        diagnostics: Vec<RsDiagnostic>,
    ) -> RsInferenceResult {
        RsInferenceResult {
            expr_types,
            pat_types,
            pat_field_types,
            expected_expr_types,
            resolved_paths,
            resolved_methods,
            resolved_fields,
            adjustments,
            overloaded_operators,
            diagnostics,
            timestamp: Instant::now(),
        }
    }

    pub fn empty() -> RsInferenceResult {
        RsInferenceResult::new(
            FxHashMap::default(),
            FxHashMap::default(),
            FxHashMap::default(),
            FxHashMap::default(),
            FxHashMap::default(),
            FxHashMap::default(),
            FxHashMap::default(),
            FxHashMap::default(),
            FxHashSet::default(),
            Vec::new(),
        )
    }

    pub fn get_resolved_method(&self, call: &PsiNode<RsMethodCall>) -> Vec<MethodResolveVariant> {
        self.resolved_methods
            .get(call)
            .map(|it| it.resolve_variants.clone())
            .unwrap_or_default()
    }

    /// The type of the resolved method: a `TyFunctionDef`, `TyFunctionPointer` or `TyClosure`.
    pub fn get_resolved_method_type(&self, call: &PsiNode<RsMethodCall>) -> Option<Ty> {
        self.resolved_methods
            .get(call)
            .and_then(|it| it.type_.clone())
    }

    pub fn get_resolved_method_subst(&self, call: &PsiNode<RsMethodCall>) -> Substitution {
        self.resolved_methods
            .get(call)
            .map(|it| it.subst.clone())
            .unwrap_or_else(Substitution::empty)
    }

    pub fn get_resolved_field(&self, call: &PsiNode<RsFieldLookup>) -> Vec<AnyRsElement> {
        self.resolved_fields.get(call).cloned().unwrap_or_default()
    }

    pub fn is_expr_type_inferred(&self, expr: &PsiNode<RsExpr>) -> bool {
        self.expr_types.contains_key(expr)
    }

    pub fn timestamp(&self) -> Instant {
        self.timestamp
    }
}

/// The result stays the same result, with its timestamp, when it follows its nodes to the
/// reparsed tree of an edited file.
impl Relocate for RsInferenceResult {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<RsInferenceResult> {
        Some(RsInferenceResult {
            expr_types: self.expr_types.relocate(relocation)?,
            pat_types: self.pat_types.relocate(relocation)?,
            pat_field_types: self.pat_field_types.relocate(relocation)?,
            expected_expr_types: self.expected_expr_types.relocate(relocation)?,
            resolved_paths: self.resolved_paths.relocate(relocation)?,
            resolved_methods: self.resolved_methods.relocate(relocation)?,
            resolved_fields: self.resolved_fields.relocate(relocation)?,
            adjustments: self.adjustments.relocate(relocation)?,
            overloaded_operators: self.overloaded_operators.relocate(relocation)?,
            diagnostics: self.diagnostics.relocate(relocation)?,
            timestamp: self.timestamp,
        })
    }
}

impl RsInferenceData for RsInferenceResult {
    fn get_expr_adjustments(&self, expr: &AnyRsElement) -> Vec<Adjustment> {
        self.adjustments.get(expr).cloned().unwrap_or_default()
    }

    fn get_expr_type(&self, expr: &PsiNode<RsExpr>) -> Ty {
        self.expr_types
            .get(expr)
            .cloned()
            .unwrap_or_else(Ty::unknown)
    }

    fn get_expected_expr_type(&self, expr: &PsiNode<RsExpr>) -> ExpectedType {
        self.expected_expr_types
            .get(expr)
            .cloned()
            .unwrap_or_else(ExpectedType::unknown)
    }

    fn get_pat_type(&self, pat: &PsiNode<RsPat>) -> Ty {
        self.pat_types.get(pat).cloned().unwrap_or_else(Ty::unknown)
    }

    fn get_pat_field_type(&self, pat_field: &PsiNode<RsPatField>) -> Ty {
        self.pat_field_types
            .get(pat_field)
            .cloned()
            .unwrap_or_else(Ty::unknown)
    }

    fn get_resolved_path(&self, expr: &PsiNode<RsPathExpr>) -> Vec<ResolvedPath> {
        self.resolved_paths.get(expr).cloned().unwrap_or_default()
    }

    fn is_overloaded_operator(&self, expr: &PsiNode<RsExpr>) -> bool {
        self.overloaded_operators.contains(&expr_element(expr))
    }
}

/// A mutable object, which is filled while we walk function body top down.
///
/// The context belongs to an [`ImplLookup`] (see [`ImplLookup::ctx`]), whose trait selection
/// shares the unification tables of the context. Operations that select traits take that
/// lookup as a parameter.
pub struct RsInferenceContext<'db> {
    pub db: &'db RoverDb,
    pub items: KnownItems,
    pub fulfill: FulfillmentContext,
    expr_types: RefCell<FxHashMap<PsiNode<RsExpr>, Ty>>,
    pat_types: RefCell<FxHashMap<PsiNode<RsPat>, Ty>>,
    pat_field_types: RefCell<FxHashMap<PsiNode<RsPatField>, Ty>>,
    expected_expr_types: RefCell<FxHashMap<PsiNode<RsExpr>, ExpectedType>>,
    resolved_paths: RefCell<FxHashMap<PsiNode<RsPathExpr>, Vec<ResolvedPath>>>,
    resolved_methods: RefCell<FxHashMap<PsiNode<RsMethodCall>, InferredMethodCallInfo>>,
    resolved_fields: RefCell<FxHashMap<PsiNode<RsFieldLookup>, Vec<AnyRsElement>>>,
    path_refinements: RefCell<Vec<(PsiNode<RsPathExpr>, TraitRef)>>,
    method_refinements: RefCell<Vec<(PsiNode<RsMethodCall>, TraitRef)>>,
    adjustments: RefCell<FxHashMap<AnyRsElement, Vec<Adjustment>>>,
    overloaded_operators: RefCell<FxHashSet<AnyRsElement>>,
    pub diagnostics: RefCell<Vec<RsDiagnostic>>,
    int_unification_table: UnificationTable<IntVar, TyInteger>,
    float_unification_table: UnificationTable<FloatVar, TyFloat>,
    var_unification_table: UnificationTable<TyVar, Ty>,
    const_unification_table: UnificationTable<CtInferVar, Const>,
    projection_cache: ProjectionCache,
    /// Whether the inferred owner belongs to a physical tree; diagnostics reported in
    /// non-physical trees (e.g. completion copies) are dropped.
    owner_is_physical: Cell<bool>,
}

impl<'db> RsInferenceContext<'db> {
    pub fn new(
        db: &'db RoverDb,
        items: KnownItems,
        options: TypeInferenceOptions,
    ) -> RsInferenceContext<'db> {
        RsInferenceContext {
            db,
            items,
            fulfill: FulfillmentContext::new(options.trace_obligations),
            expr_types: RefCell::default(),
            pat_types: RefCell::default(),
            pat_field_types: RefCell::default(),
            expected_expr_types: RefCell::default(),
            resolved_paths: RefCell::default(),
            resolved_methods: RefCell::default(),
            resolved_fields: RefCell::default(),
            path_refinements: RefCell::default(),
            method_refinements: RefCell::default(),
            adjustments: RefCell::default(),
            overloaded_operators: RefCell::default(),
            diagnostics: RefCell::default(),
            int_unification_table: UnificationTable::new(),
            float_unification_table: UnificationTable::new(),
            var_unification_table: UnificationTable::new(),
            const_unification_table: UnificationTable::new(),
            projection_cache: ProjectionCache::new(),
            owner_is_physical: Cell::new(true),
        }
    }

    pub fn start_snapshot(&self) -> Box<dyn Snapshot> {
        Box::new(CombinedSnapshot::new(vec![
            self.int_unification_table.start_snapshot(),
            self.float_unification_table.start_snapshot(),
            self.var_unification_table.start_snapshot(),
            self.const_unification_table.start_snapshot(),
            self.projection_cache.start_snapshot(),
        ]))
    }

    pub fn probe<T>(&self, action: impl FnOnce() -> T) -> T {
        let mut snapshot = self.start_snapshot();
        let result = action();
        snapshot.rollback();
        result
    }

    pub fn commit_if_not_null<T>(&self, action: impl FnOnce() -> Option<T>) -> Option<T> {
        let mut snapshot = self.start_snapshot();
        let result = action();
        if result.is_some() {
            snapshot.commit();
        } else {
            snapshot.rollback();
        }
        result
    }

    pub fn infer(
        &self,
        lookup: &ImplLookup<'db>,
        element: &AnyRsInferenceContextOwner,
    ) -> RsInferenceResult {
        let db = self.db;
        self.owner_is_physical
            .set(is_physical_element(db, &element.psi()));
        match element {
            AnyRsInferenceContextOwner::Function(function) => {
                let ret_ty = self
                    .normalize_associated_types_in(lookup, &function.raw_return_type(db), 0)
                    .value;
                let mut walker = RsTypeInferenceWalker::new(self, lookup, ret_ty);
                walker.extract_parameter_bindings(function);
                if let Some(block) = function.block(db) {
                    walker.infer_fn_body(&block);
                }
            }
            AnyRsInferenceContextOwner::ReplCodeFragmentElement(fragment) => {
                self.import_context_inference(&fragment.psi());
                RsTypeInferenceWalker::new(self, lookup, Ty::unknown())
                    .infer_repl_code_fragment(fragment);
            }
            AnyRsInferenceContextOwner::Path(path) => self.infer_path(lookup, path),
            _ => {
                let (ret_ty, expr) = self.ret_ty_and_expr(element);
                if let Some(expr) = expr {
                    RsTypeInferenceWalker::new(self, lookup, ret_ty.unwrap_or_else(Ty::unknown))
                        .infer_lambda_body(&expr);
                }
            }
        }

        self.fulfill.select_where_possible(self, lookup);

        self.fallback_unresolved_type_vars_if_possible();

        self.fulfill.select_where_possible(self, lookup);

        for ty in self.expr_types.borrow_mut().values_mut() {
            *ty = self.fully_resolve(ty);
        }
        for ty in self.expected_expr_types.borrow_mut().values_mut() {
            *ty = self.fully_resolve_with_origins(ty);
        }
        for ty in self.pat_types.borrow_mut().values_mut() {
            *ty = self.fully_resolve(ty);
        }
        for ty in self.pat_field_types.borrow_mut().values_mut() {
            *ty = self.fully_resolve(ty);
        }
        // Replace types in diagnostics for better quick fixes.
        for diagnostic in self.diagnostics.borrow_mut().iter_mut() {
            if let RsDiagnosticKind::TypeError(error) = &mut diagnostic.kind {
                *error = self.fully_resolve(error);
            }
        }
        self.fix_scalar_builtin_exprs();
        for adjustments in self.adjustments.borrow_mut().values_mut() {
            *adjustments = self.fully_resolve(adjustments);
        }

        self.perform_paths_refinement(lookup);

        let mut resolver = FullTypeWithOriginsResolver { ctx: self };
        for resolved in self.resolved_paths.borrow_mut().values_mut().flatten() {
            resolved.subst = resolved.subst.fold_values(&mut resolver);
        }
        for info in self.resolved_methods.borrow_mut().values_mut() {
            *info = self.fully_resolve_with_origins(info);
        }

        RsInferenceResult::new(
            self.expr_types.borrow().clone(),
            self.pat_types.borrow().clone(),
            self.pat_field_types.borrow().clone(),
            self.expected_expr_types.borrow().clone(),
            self.resolved_paths.borrow().clone(),
            self.resolved_methods.borrow().clone(),
            self.resolved_fields.borrow().clone(),
            self.adjustments.borrow().clone(),
            self.overloaded_operators.borrow().clone(),
            self.diagnostics.borrow().clone(),
        )
    }

    /// Starts with the types inferred in the context of the code fragment `fragment`.
    fn import_context_inference(&self, fragment: &PsiNode<RsNode>) {
        let Some(inference) = code_fragment(self.db, fragment)
            .and_then(|fragment| fragment.context().inference(self.db))
        else {
            return;
        };
        self.pat_types.borrow_mut().extend(
            inference
                .pat_types
                .iter()
                .map(|(pat, ty)| (pat.clone(), ty.clone())),
        );
        self.pat_field_types.borrow_mut().extend(
            inference
                .pat_field_types
                .iter()
                .map(|(pat, ty)| (pat.clone(), ty.clone())),
        );
        self.expr_types.borrow_mut().extend(
            inference
                .expr_types
                .iter()
                .map(|(expr, ty)| (expr.clone(), ty.clone())),
        );
    }

    /// Infers the types of the const arguments of a path in a type context.
    fn infer_path(&self, lookup: &ImplLookup<'db>, path: &PsiNode<RsPath>) {
        let db = self.db;
        let single_element = |path: &PsiNode<RsPath>| match resolve_path_raw(
            db,
            path,
            Some(lookup),
            true,
        )
        .as_slice()
        {
            [entry] => Some(entry.element()),
            _ => None,
        };
        let binding = path
            .parent(db)
            .and_then(|parent| parent.cast::<RsAssocTypeBinding>());
        let declaration = match binding {
            Some(binding) => binding
                .parent_path(db)
                .and_then(|parent_path| single_element(&parent_path))
                .and_then(|element| element.cast::<PsiNode<RsTraitItem>>())
                .and_then(|trait_| resolve_assoc_type_binding(db, &trait_, &binding))
                .map(AnyRsElement::from),
            None => single_element(path)
                .filter(|element| AnyRsGenericDeclaration::can_cast(element.raw_kind())),
        };
        let Some(declaration) = declaration else {
            return;
        };
        let mut const_parameters = Vec::new();
        let mut const_arguments = Vec::new();
        for (param, value) in path_psi_subst(db, path, &declaration, None).const_subst {
            if let Value::Present(value) = value {
                const_parameters.push(param);
                const_arguments.push(value);
            }
        }
        RsTypeInferenceWalker::new(self, lookup, Ty::unknown())
            .infer_const_argument_types(&const_parameters, &const_arguments);
    }

    /// The expected type and the expression of an owner that is inferred as a single
    /// expression.
    fn ret_ty_and_expr(
        &self,
        element: &AnyRsInferenceContextOwner,
    ) -> (Option<Ty>, Option<PsiNode<RsExpr>>) {
        let db = self.db;
        match element {
            AnyRsInferenceContextOwner::Constant(constant) => (
                constant.type_reference(db).map(|it| it.raw_type(db)),
                constant.expr(db),
            ),
            AnyRsInferenceContextOwner::ConstParameter(parameter) => (
                parameter.type_reference(db).map(|it| it.raw_type(db)),
                parameter.expr(db),
            ),
            AnyRsInferenceContextOwner::ArrayType(array) => {
                (Some(Ty::integer(TyInteger::USize)), array.expr(db))
            }
            AnyRsInferenceContextOwner::VariantDiscriminant(discriminant) => {
                let enum_ = discriminant.context_strict::<PsiNode<RsEnumItem>>(db);
                (
                    enum_.map(|it| Ty::integer(it.repr_type(db))),
                    discriminant.syntax_node(db).expr().map(PsiNode::new),
                )
            }
            AnyRsInferenceContextOwner::ExpressionCodeFragmentElement(fragment) => {
                self.import_context_inference(&fragment.psi());
                let expr = code_fragment(db, &fragment.psi())
                    .and_then(|fragment| fragment.expr())
                    .or_else(|| fragment.syntax_node(db).expr().map(PsiNode::new));
                (None, expr)
            }
            AnyRsInferenceContextOwner::DefaultParameterValue(value) => {
                (default_parameter_value_type(db, value), value.expr(db))
            }
            _ => {
                tracing::error!(
                    "Type inference is not implemented for PSI element of type `{:?}` that \
                     implement `RsInferenceContextOwner`",
                    element.kind()
                );
                (None, None)
            }
        }
    }

    /// From rustc's `fix_index_builtin_expr`: Hacky hack: During type-checking, we treat *all*
    /// operators as potentially overloaded. But then, during writeback, if we observe that
    /// something like `a+b` is (known to be) operating on scalars, we clear the overload.
    fn fix_scalar_builtin_exprs(&self) {
        let db = self.db;
        let binary_exprs: Vec<PsiNode<RsBinaryExpr>> = self
            .expr_types
            .borrow()
            .keys()
            .filter_map(|expr| expr.cast::<RsBinaryExpr>())
            .collect();
        for expr in binary_exprs {
            let Some(lhs) = expr.left(db) else {
                continue;
            };
            let Some(rhs) = expr.right(db) else {
                continue;
            };
            let both_scalar = {
                let expr_types = self.expr_types.borrow();
                let is_scalar =
                    |expr: &PsiNode<RsExpr>| expr_types.get(expr).is_some_and(|ty| ty.is_scalar());
                is_scalar(&lhs) && is_scalar(&rhs)
            };
            if !both_scalar {
                continue;
            }
            let mut adjustments = self.adjustments.borrow_mut();
            let mut remove_last = |expr: &PsiNode<RsExpr>| {
                if let Some(it) = adjustments.get_mut(&expr_element(expr)) {
                    it.pop();
                }
            };
            match expr.operator_type(db) {
                BinaryOperator::Assignment(AssignmentOp::Eq) => {}
                op @ (BinaryOperator::Arithmetic(_) | BinaryOperator::Bool(_)) => {
                    if !op.is_by_value() {
                        remove_last(&lhs);
                        remove_last(&rhs);
                    }
                }
                BinaryOperator::Assignment(AssignmentOp::ArithmeticAssignment(_)) => {
                    remove_last(&lhs);
                }
            }
        }
    }

    fn fallback_unresolved_type_vars_if_possible(&self) {
        let mut all_types: Vec<Ty> = Vec::new();
        all_types.extend(self.expr_types.borrow().values().cloned());
        all_types.extend(self.pat_types.borrow().values().cloned());
        all_types.extend(self.pat_field_types.borrow().values().cloned());
        all_types.extend(
            self.expected_expr_types
                .borrow()
                .values()
                .map(|it| it.ty.clone()),
        );
        for ty in all_types {
            ty.visit_infer_tys(|ty_infer| {
                let resolved = self.shallow_resolve(&Ty::from(ty_infer.clone()));
                if let TyKind::Infer(it) = resolved.kind() {
                    self.fallback_if_possible(it);
                }
                false
            });
        }
    }

    fn fallback_if_possible(&self, ty: &TyInfer) {
        match ty {
            TyInfer::IntVar(it) => self
                .int_unification_table
                .unify_var_value(it, TyInteger::DEFAULT),
            TyInfer::FloatVar(it) => self
                .float_unification_table
                .unify_var_value(it, TyFloat::DEFAULT),
            TyInfer::TyVar(_) => {}
        }
    }

    fn perform_paths_refinement(&self, lookup: &ImplLookup<'db>) {
        let db = self.db;
        let path_refinements = self.path_refinements.borrow().clone();
        for (path, trait_ref) in path_refinements {
            let Some(variant) = self
                .resolved_paths
                .borrow()
                .get(&path)
                .and_then(|it| it.first().cloned())
            else {
                continue;
            };
            let fn_name = variant
                .element()
                .cast::<PsiNode<RsFunction>>()
                .and_then(|it| it.name(db));
            let Some(impl_) = self.select_impl(lookup, &trait_ref) else {
                continue;
            };
            let Some(function) = impl_functions(db, &impl_).find(|it| it.name(db) == fn_name)
            else {
                continue;
            };
            let source = RsCachedImplItem::for_impl(db, &impl_).explicit_impl();
            let mut result = ResolvedPath::assoc_item(AnyRsAbstractable::from(function), source);
            // TODO remap subst
            result.subst = variant.subst;
            self.resolved_paths.borrow_mut().insert(path, vec![result]);
        }
        let method_refinements = self.method_refinements.borrow().clone();
        for (call, trait_ref) in method_refinements {
            let Some(info) = self.resolved_methods.borrow().get(&call).cloned() else {
                continue;
            };
            let Some(variant) = info.resolve_variants.first() else {
                continue;
            };
            let Some(impl_) = self.select_impl(lookup, &trait_ref) else {
                continue;
            };
            let Some(function) =
                impl_functions(db, &impl_).find(|it| it.name(db).as_ref() == Some(&variant.name))
            else {
                continue;
            };
            let source = RsCachedImplItem::for_impl(db, &impl_).explicit_impl();
            // TODO remap subst
            let variant = MethodResolveVariant {
                element: function,
                source,
                ..variant.clone()
            };
            self.resolved_methods.borrow_mut().insert(
                call,
                InferredMethodCallInfo {
                    resolve_variants: vec![variant],
                    ..info
                },
            );
        }
    }

    /// The impl selected for `trait_ref`, if it is an explicit impl.
    fn select_impl(
        &self,
        lookup: &ImplLookup<'db>,
        trait_ref: &TraitRef,
    ) -> Option<PsiNode<RsImplItem>> {
        let selection = lookup
            .select(&self.resolve_type_vars_if_possible(trait_ref), 0)
            .ok()?;
        match selection.impl_ {
            AnyRsTraitOrImpl::ImplItem(impl_) => Some(impl_),
            AnyRsTraitOrImpl::TraitItem(_) => None,
        }
    }

    pub fn is_type_inferred(&self, expr: &PsiNode<RsExpr>) -> bool {
        self.expr_types.borrow().contains_key(expr)
    }

    pub fn write_expr_ty(&self, psi: &PsiNode<RsExpr>, ty: Ty) {
        self.expr_types.borrow_mut().insert(psi.clone(), ty);
    }

    pub fn write_pat_ty(&self, psi: &PsiNode<RsPat>, ty: Ty) {
        self.pat_types.borrow_mut().insert(psi.clone(), ty);
    }

    pub fn write_pat_field_ty(&self, psi: &PsiNode<RsPatField>, ty: Ty) {
        self.pat_field_types.borrow_mut().insert(psi.clone(), ty);
    }

    pub fn write_expected_expr_ty(&self, psi: &PsiNode<RsExpr>, ty: Ty) {
        self.expected_expr_types
            .borrow_mut()
            .insert(psi.clone(), ExpectedType::new(ty));
    }

    pub fn write_expected_expr_ty_coercable(&self, psi: &PsiNode<RsExpr>) {
        if let Some(expected) = self.expected_expr_types.borrow_mut().get_mut(psi) {
            expected.coercable = true;
        }
    }

    pub fn write_path(&self, path: &PsiNode<RsPathExpr>, resolved: Vec<ResolvedPath>) {
        self.resolved_paths
            .borrow_mut()
            .insert(path.clone(), resolved);
    }

    pub fn write_path_subst(&self, path: &PsiNode<RsPathExpr>, subst: Substitution) {
        if let Some([resolved]) = self
            .resolved_paths
            .borrow_mut()
            .get_mut(path)
            .map(Vec::as_mut_slice)
        {
            resolved.subst = subst;
        }
    }

    pub fn write_resolved_method(
        &self,
        call: &PsiNode<RsMethodCall>,
        resolved_to: Vec<MethodResolveVariant>,
    ) {
        self.resolved_methods
            .borrow_mut()
            .insert(call.clone(), InferredMethodCallInfo::new(resolved_to));
    }

    /// `ty` is a `TyFunctionDef`, `TyFunctionPointer` or `TyClosure`.
    pub fn write_resolved_method_subst(
        &self,
        call: &PsiNode<RsMethodCall>,
        subst: Substitution,
        ty: Ty,
    ) {
        if let Some(info) = self.resolved_methods.borrow_mut().get_mut(call) {
            info.subst = subst;
            info.type_ = Some(ty);
        }
    }

    pub fn write_resolved_field(
        &self,
        lookup: &PsiNode<RsFieldLookup>,
        resolved_to: Vec<AnyRsElement>,
    ) {
        self.resolved_fields
            .borrow_mut()
            .insert(lookup.clone(), resolved_to);
    }

    pub fn register_path_refinement(&self, path: &PsiNode<RsPathExpr>, trait_ref: TraitRef) {
        self.path_refinements
            .borrow_mut()
            .push((path.clone(), trait_ref));
    }

    fn register_method_refinement(&self, path: &PsiNode<RsMethodCall>, trait_ref: TraitRef) {
        self.method_refinements
            .borrow_mut()
            .push((path.clone(), trait_ref));
    }

    /// Records the diagnostic if it is reported in a physical file.
    pub fn add_diagnostic(&self, diagnostic: RsDiagnostic) {
        if diagnostic.element.tree_id.is_physical() || self.owner_is_physical.get() {
            self.diagnostics.borrow_mut().push(diagnostic);
        }
    }

    pub fn apply_adjustment(&self, expr: &AnyRsElement, adjustment: Adjustment) {
        self.apply_adjustments(expr, vec![adjustment]);
    }

    pub fn apply_adjustments(&self, expr: &AnyRsElement, adjustment: Vec<Adjustment>) {
        if adjustment.is_empty() {
            return;
        }
        let unwrapped_expr = expr
            .cast::<PsiNode<RsExpr>>()
            .map(|it| unwrap_paren_exprs(self.db, &it));
        let key = match &unwrapped_expr {
            Some(it) => expr_element(it),
            None => expr.clone(),
        };

        let is_autoborrow_mut = adjustment.iter().any(|it| {
            matches!(
                it.kind,
                AdjustmentKind::BorrowReference {
                    mutability: AutoBorrowMutability::Mutable { .. },
                    ..
                }
            )
        });

        self.adjustments
            .borrow_mut()
            .entry(key)
            .or_default()
            .extend(adjustment);

        if is_autoborrow_mut && let Some(unwrapped_expr) = unwrapped_expr {
            self.convert_place_derefs_to_mutable(&unwrapped_expr);
        }
    }

    pub fn write_overloaded_operator(&self, expr: &PsiNode<RsExpr>) {
        self.overloaded_operators
            .borrow_mut()
            .insert(expr_element(expr));
    }

    pub fn report_type_mismatch(&self, element: &AnyRsElement, expected: Ty, actual: Ty) {
        self.add_diagnostic(RsDiagnostic::type_error(self.db, element, expected, actual));
    }

    pub fn can_combine_types(&self, ty1: &Ty, ty2: &Ty) -> bool {
        self.probe(|| self.combine_types(ty1, ty2).is_ok())
    }

    fn combine_types_if_ok(&self, ty1: &Ty, ty2: &Ty) -> bool {
        self.combine_types_if_ok_resolved(&self.shallow_resolve(ty1), &self.shallow_resolve(ty2))
    }

    fn combine_types_if_ok_resolved(&self, ty1: &Ty, ty2: &Ty) -> bool {
        let mut snapshot = self.start_snapshot();
        let res = self.combine_types_resolved(ty1, ty2).is_ok();
        if res {
            snapshot.commit();
        } else {
            snapshot.rollback();
        }
        res
    }

    pub fn combine_types(&self, ty1: &Ty, ty2: &Ty) -> RelateResult {
        self.combine_types_resolved(&self.shallow_resolve(ty1), &self.shallow_resolve(ty2))
    }

    fn combine_types_resolved(&self, ty1: &Ty, ty2: &Ty) -> RelateResult {
        match (ty1.kind(), ty2.kind()) {
            (TyKind::Infer(TyInfer::TyVar(var)), _) => self.combine_ty_var(var, ty2),
            (_, TyKind::Infer(TyInfer::TyVar(var))) => self.combine_ty_var(var, ty1),
            (TyKind::Infer(infer), _) => self.combine_int_or_float_var(infer, ty2),
            (_, TyKind::Infer(infer)) => self.combine_int_or_float_var(infer, ty1),
            _ => self.combine_types_no_vars(ty1, ty2),
        }
    }

    fn combine_ty_var(&self, ty1: &TyVar, ty2: &Ty) -> RelateResult {
        if let TyKind::Infer(TyInfer::TyVar(ty2)) = ty2.kind() {
            self.var_unification_table.unify_var_var(ty1, ty2);
        } else {
            let ty1r = self.var_unification_table.find_root(ty1);
            let is_ty2_contains_ty1 = ty2.visit_with(&mut OccursCheck {
                ctx: self,
                root: &ty1r,
            });
            if is_ty2_contains_ty1 {
                // "E0308 cyclic type of infinite size"
                TypeInferenceMarks::CYCLIC_TYPE.hit();
                self.var_unification_table
                    .unify_var_value(&ty1r, Ty::unknown());
            } else {
                self.var_unification_table
                    .unify_var_value(&ty1r, ty2.clone());
            }
        }
        Ok(())
    }

    fn combine_int_or_float_var(&self, ty1: &TyInfer, ty2: &Ty) -> RelateResult {
        match (ty1, ty2.kind()) {
            (TyInfer::IntVar(var1), TyKind::Infer(TyInfer::IntVar(var2))) => {
                self.int_unification_table.unify_var_var(var1, var2);
            }
            (TyInfer::IntVar(var1), TyKind::Integer(value, _)) => {
                self.int_unification_table.unify_var_value(var1, *value);
            }
            (TyInfer::FloatVar(var1), TyKind::Infer(TyInfer::FloatVar(var2))) => {
                self.float_unification_table.unify_var_var(var1, var2);
            }
            (TyInfer::FloatVar(var1), TyKind::Float(value, _)) => {
                self.float_unification_table.unify_var_value(var1, *value);
            }
            (TyInfer::TyVar(var1), _) => return self.combine_ty_var(var1, ty2),
            (TyInfer::IntVar(_) | TyInfer::FloatVar(_), _) => {
                return Err(TypeError::TypeMismatch {
                    ty1: Ty::from(ty1.clone()),
                    ty2: ty2.clone(),
                });
            }
        }
        Ok(())
    }

    pub fn combine_types_no_vars(&self, ty1: &Ty, ty2: &Ty) -> RelateResult {
        if ty1.ptr_eq(ty2) || is_same_primitive(ty1, ty2) {
            return Ok(());
        }
        match (ty1.kind(), ty2.kind()) {
            (TyKind::TypeParameter(param1), TyKind::TypeParameter(param2)) if param1 == param2 => {
                return Ok(());
            }
            (TyKind::Projection(proj1), TyKind::Projection(proj2))
                if self.combine_bound_elements(&proj1.trait_, &proj2.trait_)
                    && self.combine_bound_elements(&proj1.target, &proj2.target) =>
            {
                return self.combine_types(&proj1.type_, &proj2.type_);
            }
            (TyKind::Reference(ref1), TyKind::Reference(ref2))
                if ref1.mutability == ref2.mutability =>
            {
                return self.combine_types(&ref1.referenced, &ref2.referenced);
            }
            (TyKind::Pointer(ptr1), TyKind::Pointer(ptr2))
                if ptr1.mutability == ptr2.mutability =>
            {
                return self.combine_types(&ptr1.referenced, &ptr2.referenced);
            }
            (TyKind::Array(array1), TyKind::Array(array2))
                if array1.size().is_none()
                    || array2.size().is_none()
                    || array1.size() == array2.size() =>
            {
                return self
                    .combine_types(&array1.base, &array2.base)
                    .and_then(|()| self.combine_consts(&array1.const_, &array2.const_));
            }
            (TyKind::Slice(slice1), TyKind::Slice(slice2)) => {
                return self.combine_types(&slice1.element_type, &slice2.element_type);
            }
            (TyKind::Tuple(tuple1), TyKind::Tuple(tuple2))
                if tuple1.types.len() == tuple2.types.len() =>
            {
                return self.combine_type_pairs(&zip_cloned(&tuple1.types, &tuple2.types));
            }
            (TyKind::Adt(adt1), TyKind::Adt(adt2)) if adt1.item == adt2.item => {
                return self
                    .combine_type_pairs(&zip_cloned(&adt1.type_arguments, &adt2.type_arguments))
                    .and_then(|()| {
                        self.combine_const_pairs(&zip_cloned(
                            &adt1.const_arguments,
                            &adt2.const_arguments,
                        ))
                    });
            }
            (TyKind::TraitObject(object1), TyKind::TraitObject(object2))
                if match (
                    object1.principal_trait(self.db),
                    object2.principal_trait(self.db),
                ) {
                    (Some(trait1), Some(trait2)) => self.combine_bound_elements(trait1, trait2),
                    _ => false,
                } =>
            {
                return Ok(());
            }
            (TyKind::Anon(anon1), TyKind::Anon(anon2))
                if anon1.definition.is_some() && anon1.definition == anon2.definition =>
            {
                return Ok(());
            }
            _ => {}
        }
        if let (Some(sig1), Some(sig2)) = (fn_sig(ty1), fn_sig(ty2)) {
            let is_same_kind = match (ty1.kind(), ty2.kind()) {
                (TyKind::FunctionPointer(_), TyKind::FunctionPointer(_)) => true,
                (TyKind::FunctionDef(def1), TyKind::FunctionDef(def2)) => def1.def == def2.def,
                (TyKind::Closure(closure1), TyKind::Closure(closure2)) => {
                    closure1.def == closure2.def
                }
                _ => false,
            };
            if sig1.param_types.len() == sig2.param_types.len() && is_same_kind {
                return self
                    .combine_type_pairs(&zip_cloned(&sig1.param_types, &sig2.param_types))
                    .and_then(|()| self.combine_types(&sig1.ret_type, &sig2.ret_type))
                    .and_then(|()| self.combine_unsafety(ty1, ty2));
            }
        }
        if ty1.is_never() || ty2.is_never() {
            return Ok(());
        }
        Err(TypeError::TypeMismatch {
            ty1: ty1.clone(),
            ty2: ty2.clone(),
        })
    }

    pub fn combine_consts(&self, const1: &Const, const2: &Const) -> RelateResult {
        self.combine_consts_resolved(&self.shallow_resolve(const1), &self.shallow_resolve(const2))
    }

    fn combine_consts_resolved(&self, const1: &Const, const2: &Const) -> RelateResult {
        match (const1.kind(), const2.kind()) {
            (ConstKind::InferVar(var), _) => self.combine_const_var(var, const2),
            (_, ConstKind::InferVar(var)) => self.combine_const_var(var, const1),
            _ => self.combine_consts_no_vars(const1, const2),
        }
    }

    fn combine_const_var(&self, const1: &CtInferVar, const2: &Const) -> RelateResult {
        if let ConstKind::InferVar(const2) = const2.kind() {
            self.const_unification_table.unify_var_var(const1, const2);
        } else {
            let const1r = self.const_unification_table.find_root(const1);
            self.const_unification_table
                .unify_var_value(&const1r, const2.clone());
        }
        Ok(())
    }

    fn combine_consts_no_vars(&self, const1: &Const, const2: &Const) -> RelateResult {
        let is_unevaluated = |it: &Const| matches!(it.kind(), ConstKind::Unevaluated(_));
        if const1.ptr_eq(const2)
            || const1.is_unknown()
            || const2.is_unknown()
            || is_unevaluated(const1)
            || is_unevaluated(const2)
            || const1 == const2
        {
            Ok(())
        } else {
            Err(TypeError::ConstMismatch {
                const1: const1.clone(),
                const2: const2.clone(),
            })
        }
    }

    /// `ty1` and `ty2` are `TyFunctionDef`, `TyFunctionPointer` or `TyClosure`.
    fn combine_unsafety(&self, ty1: &Ty, ty2: &Ty) -> RelateResult {
        let unsafety1 = fn_sig(ty1).map(|it| it.unsafety);
        let unsafety2 = fn_sig(ty2).map(|it| it.unsafety);
        if unsafety1 == unsafety2 {
            Ok(())
        } else {
            Err(TypeError::TypeMismatch {
                ty1: ty1.clone(),
                ty2: ty2.clone(),
            })
        }
    }

    pub fn combine_type_pairs(&self, pairs: &[(Ty, Ty)]) -> RelateResult {
        self.combine_pairs(pairs, |ty1, ty2| self.combine_types(ty1, ty2))
    }

    pub fn combine_const_pairs(&self, pairs: &[(Const, Const)]) -> RelateResult {
        self.combine_pairs(pairs, |const1, const2| self.combine_consts(const1, const2))
    }

    fn combine_pairs<T>(
        &self,
        pairs: &[(T, T)],
        mut combine: impl FnMut(&T, &T) -> RelateResult,
    ) -> RelateResult {
        let mut can_unify = Ok(());
        for (k1, k2) in pairs {
            if let Err(err) = combine(k1, k2) {
                can_unify = Err(err);
            }
        }
        can_unify
    }

    pub fn combine_trait_refs(&self, ref1: &TraitRef, ref2: &TraitRef) -> bool {
        ref1.trait_.element == ref2.trait_.element
            && self.combine_types(&ref1.self_ty, &ref2.self_ty).is_ok()
            && ref1
                .trait_
                .subst
                .zip_type_values(&ref2.trait_.subst)
                .iter()
                .all(|(a, b)| self.combine_types(a, b).is_ok())
            && ref1
                .trait_
                .subst
                .zip_const_values(&ref2.trait_.subst)
                .iter()
                .all(|(a, b)| self.combine_consts(a, b).is_ok())
    }

    pub fn combine_bound_elements<T: PartialEq>(
        &self,
        be1: &BoundElement<T>,
        be2: &BoundElement<T>,
    ) -> bool {
        let assoc_pairs: Vec<(Ty, Ty)> = be1
            .assoc
            .iter()
            .filter_map(|(key, ty1)| be2.assoc.get(key).map(|ty2| (ty1.clone(), ty2.clone())))
            .collect();
        be1.element == be2.element
            && self
                .combine_type_pairs(&be1.subst.zip_type_values(&be2.subst))
                .is_ok()
            && self
                .combine_const_pairs(&be1.subst.zip_const_values(&be2.subst))
                .is_ok()
            && self.combine_type_pairs(&assoc_pairs).is_ok()
    }

    pub fn try_coerce(
        &self,
        lookup: &ImplLookup<'db>,
        inferred: &Ty,
        expected: &Ty,
    ) -> CoerceResult {
        if inferred.ptr_eq(expected) {
            return Ok(CoerceOk::default());
        }
        if inferred.is_never() {
            return Ok(CoerceOk {
                adjustments: vec![Adjustment::never_to_any(expected.clone())],
                obligations: Vec::new(),
            });
        }
        if matches!(inferred.kind(), TyKind::Infer(TyInfer::TyVar(_))) {
            return self.combine_types(inferred, expected).into_coerce_result();
        }
        if let Some(unsize) =
            self.commit_if_not_null(|| self.coerce_unsized(lookup, inferred, expected))
        {
            return Ok(unsize);
        }
        match (inferred.kind(), expected.kind()) {
            // Coerce reference to pointer
            (TyKind::Reference(inferred_ref), TyKind::Pointer(expected_ptr))
                if Self::coerce_mutability(inferred_ref.mutability, expected_ptr.mutability) =>
            {
                self.combine_types(&inferred_ref.referenced, &expected_ptr.referenced)
                    .map(|()| CoerceOk {
                        adjustments: vec![
                            Adjustment::deref(inferred_ref.referenced.clone(), None),
                            Adjustment::borrow_pointer(expected_ptr.clone()),
                        ],
                        obligations: Vec::new(),
                    })
            }
            // Coerce mutable pointer to const pointer
            (TyKind::Pointer(inferred_ptr), TyKind::Pointer(expected_ptr))
                if inferred_ptr.mutability.is_mut() && !expected_ptr.mutability.is_mut() =>
            {
                self.combine_types(&inferred_ptr.referenced, &expected_ptr.referenced)
                    .map(|()| CoerceOk {
                        adjustments: vec![Adjustment::mut_to_const_pointer(expected_ptr.clone())],
                        obligations: Vec::new(),
                    })
            }
            // Coerce references
            (TyKind::Reference(inferred_ref), TyKind::Reference(expected_ref))
                if Self::coerce_mutability(inferred_ref.mutability, expected_ref.mutability) =>
            {
                self.coerce_reference(lookup, inferred_ref, expected_ref)
            }
            (TyKind::Closure(closure), TyKind::FunctionPointer(expected_fn)) => {
                // TODO: check for captured variables
                let fn_ptr = TyFunctionPointer::new(FnSig {
                    unsafety: expected_fn.fn_sig.unsafety,
                    ..closure.fn_sig.clone()
                });
                self.combine_types(&Ty::from(fn_ptr), expected)
                    .map(|()| CoerceOk {
                        adjustments: vec![Adjustment::closure_fn_pointer(expected_fn.clone())],
                        obligations: Vec::new(),
                    })
            }
            (TyKind::FunctionDef(fn_def), TyKind::FunctionPointer(expected_fn)) => {
                // FIXME: Provide better error messages. Current message will only mention
                //  function signature, which is not the reason for the error
                let db = self.db;
                if fn_def.def.is_intrinsic(db) {
                    // Intrinsics are not coercible to function pointers
                    Err(TypeError::TypeMismatch {
                        ty1: inferred.clone(),
                        ty2: expected.clone(),
                    })
                } else if expected_fn.fn_sig.unsafety == Unsafety::Normal
                    && fn_def
                        .def
                        .query_attributes(db)
                        .has_attribute(db, "target_feature")
                {
                    // Safe `#[target_feature]` functions are not assignable to safe fn
                    // pointers (RFC 2396).
                    Err(TypeError::TypeMismatch {
                        ty1: inferred.clone(),
                        ty2: expected.clone(),
                    })
                } else {
                    let adjustments = vec![Adjustment::reify_fn_pointer(TyFunctionPointer::new(
                        fn_def.fn_sig.clone(),
                    ))];
                    self.coerce_from_safe_fn(inferred, expected_fn, adjustments)
                }
            }
            (TyKind::FunctionPointer(_), TyKind::FunctionPointer(expected_fn)) => {
                self.coerce_from_safe_fn(inferred, expected_fn, Vec::new())
            }
            _ => self.combine_types(inferred, expected).into_coerce_result(),
        }
    }

    /// `inferred` is a `TyFunctionDef` or `TyFunctionPointer`.
    fn coerce_from_safe_fn(
        &self,
        inferred: &Ty,
        expected: &TyFunctionPointer,
        adjustments: Vec<Adjustment>,
    ) -> CoerceResult {
        let Some(inferred_sig) = fn_sig(inferred) else {
            return self
                .combine_types(inferred, &Ty::from(expected.clone()))
                .into_coerce_result();
        };
        let mut final_adjustments = adjustments;
        let inf = if inferred_sig.unsafety == Unsafety::Normal
            && expected.fn_sig.unsafety == Unsafety::Unsafe
        {
            final_adjustments.push(Adjustment::unsafe_fn_pointer(expected.clone()));
            TyFunctionPointer::new(FnSig {
                unsafety: Unsafety::Unsafe,
                ..inferred_sig.clone()
            })
        } else {
            TyFunctionPointer::new(inferred_sig.clone())
        };
        self.combine_types(&Ty::from(inf), &Ty::from(expected.clone()))
            .map(|()| CoerceOk {
                adjustments: final_adjustments,
                obligations: Vec::new(),
            })
    }

    /// `&[T; n]` or `&mut [T; n]` -> `&[T]`, or `&mut [T; n]` -> `&mut [T]`, or
    /// `&Concrete` -> `&Trait`, etc.
    ///
    /// Mirrors rustc's `coerce_unsized`
    /// <https://github.com/rust-lang/rust/blob/97d48bec2d/compiler/rustc_typeck/src/check/coercion.rs#L486>
    fn coerce_unsized(
        &self,
        lookup: &ImplLookup<'db>,
        source: &Ty,
        target: &Ty,
    ) -> Option<CoerceOk> {
        let is_ty_var = |ty: &Ty| matches!(ty.kind(), TyKind::Infer(TyInfer::TyVar(_)));
        if is_ty_var(source) || is_ty_var(target) {
            return None;
        }

        // Optimization: return early if unsizing is not needed to match types. Raw pointers
        // are scalars, but `*const T: CoerceUnsized<*const U>` when `T: Unsize<U>`
        let is_pointer = matches!(target.kind(), TyKind::Pointer(_));
        if target.is_scalar() && !is_pointer || self.can_combine_types(source, target) {
            return None;
        }

        let db = self.db;
        let unsize_trait = self.items.unsize(db)?;
        let coerce_unsized_trait = self.items.coerce_unsized(db)?;
        let traits = [unsize_trait.clone(), coerce_unsized_trait.clone()];

        let reborrow = match (source.kind(), target.kind()) {
            (TyKind::Reference(source_ref), TyKind::Reference(target_ref)) => {
                if !Self::coerce_mutability(source_ref.mutability, target_ref.mutability) {
                    return None;
                }
                Some((
                    Adjustment::deref(source_ref.referenced.clone(), None),
                    Adjustment::borrow_reference(TyReference::new(
                        source_ref.referenced.clone(),
                        target_ref.mutability,
                    )),
                ))
            }
            (TyKind::Reference(source_ref), TyKind::Pointer(target_ptr)) => {
                if !Self::coerce_mutability(source_ref.mutability, target_ptr.mutability) {
                    return None;
                }
                Some((
                    Adjustment::deref(source_ref.referenced.clone(), None),
                    Adjustment::borrow_pointer(TyPointer::new(
                        source_ref.referenced.clone(),
                        target_ptr.mutability,
                    )),
                ))
            }
            (TyKind::Pointer(source_ptr), TyKind::Pointer(target_ptr)) => {
                if !Self::coerce_mutability(source_ptr.mutability, target_ptr.mutability) {
                    return None;
                }
                Some((
                    Adjustment::deref(source_ptr.referenced.clone(), None),
                    Adjustment::borrow_pointer(TyPointer::new(
                        source_ptr.referenced.clone(),
                        target_ptr.mutability,
                    )),
                ))
            }
            _ => None,
        };
        let coerce_source = match &reborrow {
            Some((_, borrow)) => borrow.target.clone(),
            None => source.clone(),
        };

        let mut adjustments = Vec::new();
        if let Some((deref, borrow)) = reborrow {
            adjustments.push(deref);
            adjustments.push(borrow);
        }
        adjustments.push(Adjustment::unsize(target.clone()));
        let mut result_obligations = Vec::new();

        let mut queue = VecDeque::from([Obligation::from_predicate(Predicate::trait_(
            TraitRef::new(
                coerce_source,
                coerce_unsized_trait.with_subst(db, std::slice::from_ref(target)),
            ),
        ))]);

        while let Some(obligation) = queue.pop_front() {
            let predicate = self.resolve_type_vars_if_possible(&obligation.predicate);
            let trait_ref = match &predicate {
                Predicate::Trait { trait_, .. } if traits.contains(&trait_.trait_.element) => {
                    trait_
                }
                _ => {
                    result_obligations.push(obligation);
                    continue;
                }
            };
            match lookup.select(trait_ref, obligation.recursion_depth) {
                SelectionResult::Err => return None,
                SelectionResult::Ok(selection) => queue.extend(selection.nested_obligations),
                SelectionResult::Ambiguous(_) => {
                    if trait_ref.trait_.element != unsize_trait {
                        return None;
                    }
                    let unsize_ty = trait_ref.trait_.single_param_value(db);
                    match (trait_ref.self_ty.kind(), unsize_ty.kind()) {
                        (TyKind::Infer(TyInfer::TyVar(self_ty)), TyKind::TraitObject(_))
                            if self.type_var_is_sized(self_ty) =>
                        {
                            result_obligations.push(obligation);
                        }
                        _ => return None,
                    }
                }
            }
        }

        Some(CoerceOk {
            adjustments,
            obligations: result_obligations,
        })
    }

    fn type_var_is_sized(&self, ty: &TyVar) -> bool {
        let Some(sized) = self.items.sized(self.db) else {
            return false;
        };
        let ty = Ty::from(TyInfer::TyVar(ty.clone()));
        self.fulfill
            .pending_obligations()
            .iter()
            .any(|it| match &it.obligation.predicate {
                Predicate::Trait { trait_, .. } => {
                    trait_.self_ty == ty && trait_.trait_.element == sized
                }
                _ => false,
            })
    }

    fn coerce_mutability(from: Mutability, to: Mutability) -> bool {
        from == to || from.is_mut() && !to.is_mut()
    }

    /// Reborrows `&mut A` to `&mut B` and `&(mut) A` to `&B`. To match `A` with `B`, autoderef
    /// will be performed.
    fn coerce_reference(
        &self,
        lookup: &ImplLookup<'db>,
        inferred: &TyReference,
        expected: &TyReference,
    ) -> CoerceResult {
        let expected_ty = Ty::from(expected.clone());
        let mut autoderef = lookup.coercion_sequence(Ty::from(inferred.clone()));
        autoderef.next();
        while let Some(deref_ty) = autoderef.next() {
            // TODO proper handling of lifetimes
            let deref_ty_ref = TyReference {
                region: expected.region.clone(),
                ..TyReference::new(deref_ty, expected.mutability)
            };
            if self.combine_types_if_ok(&Ty::from(deref_ty_ref.clone()), &expected_ty) {
                // Deref `&a` to `a` and then reborrow as `&a`. No-op. See rustc's
                // `coerce_borrowed_pointer`
                let is_trivial_reborrow = autoderef.step_count() == 1
                    && inferred.mutability == expected.mutability
                    && !expected.mutability.is_mut();

                if !is_trivial_reborrow {
                    let mut adjustments = autoderef.steps().to_adjustments(self.db, &self.items);
                    adjustments.push(Adjustment::borrow_reference(deref_ty_ref));
                    return Ok(CoerceOk {
                        adjustments,
                        obligations: autoderef.obligations(),
                    });
                }
                return Ok(CoerceOk {
                    adjustments: Vec::new(),
                    obligations: autoderef.obligations(),
                });
            }
        }

        Err(TypeError::TypeMismatch {
            ty1: Ty::from(inferred.clone()),
            ty2: expected_ty,
        })
    }

    pub fn shallow_resolve<T: TypeFoldable>(&self, value: &T) -> T {
        value.fold_with(&mut ShallowResolver { ctx: self })
    }

    pub fn resolve_type_vars_with_obligations(&self, lookup: &ImplLookup<'db>, ty: &Ty) -> Ty {
        if !ty.needs_infer() {
            return ty.clone();
        }
        let ty_res = self.resolve_type_vars_if_possible(ty);
        if !ty_res.needs_infer() {
            return ty_res;
        }
        self.fulfill.select_where_possible(self, lookup);
        self.resolve_type_vars_if_possible(&ty_res)
    }

    pub fn resolve_type_vars_if_possible<T: TypeFoldable>(&self, value: &T) -> T {
        value.fold_with(&mut OpportunisticVarResolver { ctx: self })
    }

    /// Full type resolution replaces all type and const variables with their concrete results.
    pub fn fully_resolve<T: TypeFoldable>(&self, value: &T) -> T {
        let resolved = value.fold_with(&mut FullTypeResolver { ctx: self });
        debug_assert!(!resolved.has_ty_placeholder());
        resolved
    }

    /// Similar to [`Self::fully_resolve`], but replaces unresolved [`TyInfer::TyVar`] to its
    /// [`TyVar::origin`] instead of `TyUnknown`.
    pub fn fully_resolve_with_origins<T: TypeFoldable>(&self, value: &T) -> T {
        value.fold_with(&mut FullTypeWithOriginsResolver { ctx: self })
    }

    pub fn type_var_for_param(&self, ty: TyTypeParameter) -> Ty {
        TyInfer::ty_var(Some(Ty::from(ty)))
    }

    pub fn const_var_for_param(&self, const_: CtConstParameter) -> Const {
        let origin = Const::new(ConstKind::ConstParameter(const_));
        Const::new(ConstKind::InferVar(CtInferVar::new(Some(origin))))
    }

    pub fn fully_normalize_associated_types_in<T: TypeFoldable>(
        &self,
        lookup: &ImplLookup<'db>,
        ty: &T,
    ) -> T {
        let TyWithObligations {
            value: normalized_ty,
            obligations,
        } = self.normalize_associated_types_in(lookup, ty, 0);
        for obligation in obligations {
            self.fulfill.register_predicate_obligation(self, obligation);
        }
        self.fulfill.select_where_possible(self, lookup);
        self.fully_resolve(&normalized_ty)
    }

    /// Deeply normalize projection types. See [`Self::normalize_projection_type`].
    pub fn normalize_associated_types_in<T: TypeFoldable>(
        &self,
        lookup: &ImplLookup<'db>,
        ty: &T,
        recursion_depth: usize,
    ) -> TyWithObligations<T> {
        let mut obligations = Vec::new();
        let norm_ty = ty.fold_ty_projection_with(|projection_ty| {
            let norm_ty = self.normalize_projection_type(lookup, projection_ty, recursion_depth);
            obligations.extend(norm_ty.obligations);
            norm_ty.value
        });
        TyWithObligations {
            value: norm_ty,
            obligations,
        }
    }

    /// Normalize a specific projection like `<T as Trait>::Item`. The result is always a type
    /// (and possibly additional obligations). If ambiguity arises, which implies that there are
    /// unresolved type variables in the projection, we will substitute a fresh type variable
    /// `$X` and generate a new obligation `<T as Trait>::Item == $X` for later.
    fn normalize_projection_type(
        &self,
        lookup: &ImplLookup<'db>,
        projection_ty: &TyProjection,
        recursion_depth: usize,
    ) -> TyWithObligations<Ty> {
        self.opt_normalize_projection_type(lookup, projection_ty, recursion_depth)
            .unwrap_or_else(|| {
                let ty_var = TyInfer::ty_var(Some(Ty::from(projection_ty.clone())));
                let obligation = Obligation::new(
                    recursion_depth + 1,
                    Predicate::Projection {
                        projection_ty: projection_ty.clone(),
                        ty: ty_var.clone(),
                    },
                );
                TyWithObligations {
                    value: ty_var,
                    obligations: vec![obligation],
                }
            })
    }

    /// Normalize a specific projection like `<T as Trait>::Item`. The result is always a type
    /// (and possibly additional obligations). Returns `None` in the case of ambiguity, which
    /// indicates that there are unbound type variables.
    pub fn opt_normalize_projection_type(
        &self,
        lookup: &ImplLookup<'db>,
        projection_ty: &TyProjection,
        recursion_depth: usize,
    ) -> Option<TyWithObligations<Ty>> {
        let resolved = self.resolve_type_vars_if_possible(&Ty::from(projection_ty.clone()));
        let resolved = match resolved.kind() {
            TyKind::Projection(it) => it,
            _ => projection_ty,
        };
        self.opt_normalize_projection_type_resolved(lookup, resolved, recursion_depth)
    }

    /// See [`Self::opt_normalize_projection_type`].
    fn opt_normalize_projection_type_resolved(
        &self,
        lookup: &ImplLookup<'db>,
        projection_ty: &TyProjection,
        recursion_depth: usize,
    ) -> Option<TyWithObligations<Ty>> {
        if matches!(projection_ty.type_.kind(), TyKind::Infer(TyInfer::TyVar(_))) {
            return None;
        }

        match self.projection_cache.try_start(projection_ty) {
            Some(ProjectionCacheEntry::Ambiguous) => {
                // If we found ambiguity the last time, that generally means we will continue to
                // do so until some type in the key changes (and we know it hasn't, because we
                // just fully resolved it).
                // TODO rustc has an exception for closure types here
                None
            }
            Some(ProjectionCacheEntry::InProgress) => {
                // While normalized A::B we are asked to normalize A::B.
                TypeInferenceMarks::RECURSIVE_PROJECTION_NORMALIZATION.hit();
                Some(TyWithObligations::new(Ty::unknown()))
            }
            Some(ProjectionCacheEntry::Error) => {
                // TODO report an error. See rustc's `normalize_to_error`
                Some(TyWithObligations::new(Ty::unknown()))
            }
            Some(ProjectionCacheEntry::NormalizedTy(mut ty)) => {
                // If we find the value in the cache, then return it along with the obligations
                // that went along with it. Note that, when using a fulfillment context, these
                // obligations could in principle be ignored: they have already been registered
                // when the cache entry was created (and hence the new ones will quickly be
                // discarded as duplicated). But when doing trait evaluation this is not the
                // case. (See rustc's https://github.com/rust-lang/rust/issues/43132 )
                if !self.has_unresolved_type_vars(&ty.value) {
                    // Once we have inferred everything we need to know, we can ignore the
                    // `obligations` from that point on.
                    ty = TyWithObligations::new(ty.value);
                    self.projection_cache.put_ty(projection_ty, ty.clone());
                }
                Some(ty)
            }
            None => match lookup.select_projection_ty_projection(projection_ty, recursion_depth) {
                SelectionResult::Ok(result) => {
                    let result = result
                        .unwrap_or_else(|| TyWithObligations::new(Ty::from(projection_ty.clone())));
                    self.projection_cache.put_ty(
                        projection_ty,
                        self.prune_cache_value_obligations(result.clone()),
                    );
                    Some(result)
                }
                SelectionResult::Err => {
                    self.projection_cache.error(projection_ty);
                    // TODO report an error. See rustc's `normalize_to_error`
                    Some(TyWithObligations::new(Ty::unknown()))
                }
                SelectionResult::Ambiguous(_) => {
                    self.projection_cache.ambiguous(projection_ty);
                    None
                }
            },
        }
    }

    /// If there are unresolved type variables, then we need to include any subobligations that
    /// bind them, at least until those type variables are fully resolved.
    fn prune_cache_value_obligations(&self, ty: TyWithObligations<Ty>) -> TyWithObligations<Ty> {
        if !self.has_unresolved_type_vars(&ty.value) {
            return TyWithObligations::new(ty.value);
        }

        // If we found a `T: Foo<X = U>` predicate, let's check if `U` references any
        // unresolved type variables. In principle, we only care if this projection can help
        // resolve any of the type variables found in `result.value` -- but we just check for
        // any type variables here, for fear of indirect obligations (e.g., we project to `?0`,
        // but we have `T: Foo<X = ?1>` and `?1: Bar<X = ?0>`).
        //
        // We are only interested in `T: Foo<X = U>` predicates, where `U` references one of
        // `unresolved_type_vars`.
        let obligations = ty
            .obligations
            .into_iter()
            .filter(|it| {
                matches!(it.predicate, Predicate::Projection { .. })
                    && self.has_unresolved_type_vars(&it.predicate)
            })
            .collect();

        TyWithObligations {
            value: ty.value,
            obligations,
        }
    }

    fn has_unresolved_type_vars<T: TypeFoldable>(&self, ty: &T) -> bool {
        ty.visit_with(&mut UnresolvedTypeVarsVisitor { ctx: self })
    }

    pub fn has_resolvable_type_vars<T: TypeFoldable>(&self, ty: &T) -> bool {
        ty.visit_infer_tys(|it| {
            let ty = Ty::from(it.clone());
            ty != self.shallow_resolve(&ty)
        })
    }

    /// Return true if `ty` was instantiated or unified with another type variable.
    pub fn is_type_var_affected(&self, ty: &TyVar) -> bool {
        self.var_unification_table.find_root(ty) != *ty
            || self.var_unification_table.find_value(ty).is_some()
    }

    pub fn instantiate_bounds(
        &self,
        lookup: &ImplLookup<'db>,
        bounds: &[Predicate],
        subst: &Substitution,
        recursion_depth: usize,
    ) -> Vec<Obligation> {
        let mut obligations = Vec::new();
        for bound in bounds {
            let normalized = self.normalize_associated_types_in(
                lookup,
                &bound.substitute(subst),
                recursion_depth,
            );
            obligations.extend(normalized.obligations);
            obligations.push(Obligation::new(recursion_depth, normalized.value));
        }
        obligations
    }

    /// Creates type and const variables for the generic parameters of `element` (and `Self`, if
    /// `self_ty` is given), registers the obligations of its bounds and returns the substitution.
    pub fn instantiate_bounds_rs_generic_declaration(
        &self,
        lookup: &ImplLookup<'db>,
        element: &AnyRsGenericDeclaration,
        self_ty: Option<Ty>,
        subst: &Substitution,
    ) -> Substitution {
        let db = self.db;
        let mut type_subst: FxIndexMap<TyTypeParameter, Ty> = element
            .generics(db)
            .into_iter()
            .map(|it| {
                let var = self.type_var_for_param(it.clone());
                (it, var)
            })
            .collect();
        if let Some(self_ty) = self_ty {
            type_subst.insert(TyTypeParameter::self_(), self_ty);
        }
        let const_subst: FxIndexMap<CtConstParameter, Const> = element
            .const_generics(db)
            .into_iter()
            .map(|it| {
                let var = self.const_var_for_param(it.clone());
                (it, var)
            })
            .collect();
        let map = subst + &Substitution::new(type_subst, FxIndexMap::default(), const_subst);
        for obligation in self.instantiate_bounds(lookup, &element.predicates(db), &map, 0) {
            self.fulfill.register_predicate_obligation(self, obligation);
        }
        map
    }

    /// Checks that `self_ty` satisfies all trait bounds of the `source`.
    pub fn can_evaluate_bounds(
        &self,
        lookup: &ImplLookup<'db>,
        source: &TraitImplSource,
        self_ty: &Ty,
    ) -> bool {
        match source {
            TraitImplSource::ExplicitImpl(cached_impl) => {
                self.can_evaluate_bounds_rs_impl_item(lookup, &cached_impl.impl_, self_ty)
            }
            TraitImplSource::Derived(trait_) | TraitImplSource::Builtin(trait_) => {
                if !trait_.type_parameters(self.db).is_empty() {
                    return true;
                }
                lookup.can_select(
                    &TraitRef::new(self_ty.clone(), BoundElement::new(trait_.clone())),
                    0,
                )
            }
            _ => true,
        }
    }

    /// Checks that `self_ty` satisfies all trait bounds of the `impl_`.
    fn can_evaluate_bounds_rs_impl_item(
        &self,
        lookup: &ImplLookup<'db>,
        impl_: &PsiNode<RsImplItem>,
        self_ty: &Ty,
    ) -> bool {
        let db = self.db;
        let ff = FulfillmentContext::new(false);
        let declaration = AnyRsGenericDeclaration::from(impl_.clone());
        let subst = Substitution::new(
            declaration
                .generics(db)
                .into_iter()
                .map(|it| {
                    let var = self.type_var_for_param(it.clone());
                    (it, var)
                })
                .collect(),
            FxIndexMap::default(),
            declaration
                .const_generics(db)
                .into_iter()
                .map(|it| {
                    let var = self.const_var_for_param(it.clone());
                    (it, var)
                })
                .collect(),
        );
        self.probe(|| {
            for obligation in
                self.instantiate_bounds(lookup, &declaration.predicates(db), &subst, 0)
            {
                ff.register_predicate_obligation(self, obligation);
            }
            if let Some(type_reference) = impl_.type_reference(db) {
                let impl_self_ty = type_reference.raw_type(db).substitute(&subst);
                let _ = self.combine_types(self_ty, &impl_self_ty);
            }
            ff.select_until_error(self, lookup)
        })
    }

    pub fn instantiate_method_owner_substitution_assoc_item_scope_entry_base(
        &self,
        lookup: &ImplLookup<'db>,
        callee: &AssocItemScopeEntry,
        method_call: Option<&PsiNode<RsMethodCall>>,
    ) -> Substitution {
        self.instantiate_method_owner_substitution_for_source(
            lookup,
            &callee.source,
            &callee.self_ty,
            &callee.element,
            method_call,
        )
    }

    pub fn instantiate_method_owner_substitution_method_pick(
        &self,
        lookup: &ImplLookup<'db>,
        callee: &MethodPick,
        method_call: Option<&PsiNode<RsMethodCall>>,
    ) -> Substitution {
        self.instantiate_method_owner_substitution_for_source(
            lookup,
            &callee.source,
            &callee.formal_self_ty,
            &AnyRsAbstractable::from(callee.element.clone()),
            method_call,
        )
    }

    fn instantiate_method_owner_substitution_for_source(
        &self,
        lookup: &ImplLookup<'db>,
        source: &TraitImplSource,
        self_ty: &Ty,
        element: &AnyRsAbstractable,
        method_call: Option<&PsiNode<RsMethodCall>>,
    ) -> Substitution {
        let db = self.db;
        match source {
            TraitImplSource::ExplicitImpl(cached_impl) => {
                let type_parameters = self.instantiate_bounds_rs_generic_declaration(
                    lookup,
                    &AnyRsGenericDeclaration::from(cached_impl.impl_.clone()),
                    None,
                    &Substitution::empty(),
                );
                if let Some(impl_self_ty) = source.type_(db) {
                    let _ = self.combine_types(self_ty, &impl_self_ty.substitute(&type_parameters));
                }
                if matches!(element.owner(db), RsAbstractableOwner::Trait(_)) {
                    source
                        .implemented_trait(db)
                        .map(|it| it.substitute(&type_parameters).subst)
                        .unwrap_or_default()
                } else {
                    type_parameters
                }
            }
            TraitImplSource::TraitBound { value, .. } => lookup
                .get_env_bound_transitively_for(self_ty)
                .into_iter()
                .find(|it| it.element == *value)
                .map(|it| it.subst)
                .unwrap_or_default(),
            TraitImplSource::ProjectionBound(value) => {
                let TyKind::Projection(self_ty) = self_ty.kind() else {
                    return Substitution::empty();
                };
                let self_subst =
                    FxIndexMap::from_iter([(TyTypeParameter::self_(), self_ty.type_.clone())])
                        .to_type_subst();
                let subst = &(&self_ty.trait_.subst + &self_ty.target.subst) + &self_subst;
                let projection = Ty::from(self_ty.clone());
                AnyRsGenericDeclaration::from(self_ty.trait_.element.clone())
                    .bounds(db)
                    .into_iter()
                    .filter(|it| {
                        self.probe(|| {
                            self.combine_types(&it.self_ty.substitute(&subst), &projection)
                        })
                        .is_ok()
                    })
                    .flat_map(|it| it.flatten_hierarchy(db))
                    .find(|it| it.trait_.element == *value)
                    .map(|it| it.trait_.subst.substitute_in_values(&subst))
                    .unwrap_or_default()
            }
            TraitImplSource::Derived(_) => Substitution::empty(),
            TraitImplSource::Object(value) => {
                let bounds = match self_ty.kind() {
                    TyKind::Anon(it) => it.get_trait_bounds_transitively(db),
                    TyKind::TraitObject(it) => it.get_trait_bounds_transitively(db),
                    _ => return Substitution::empty(),
                };
                bounds
                    .into_iter()
                    .find(|it| it.element == *value)
                    .map(|it| it.subst)
                    .unwrap_or_default()
            }
            TraitImplSource::Collapsed(trait_) | TraitImplSource::Builtin(trait_) => {
                // Method has been resolved to a trait, so we should add a predicate
                // `Self : Trait<Args>` to select args and also refine method path if possible.
                // Method path refinement needed if there are multiple impls of the same trait
                // to the same type
                let declaration = AnyRsGenericDeclaration::from(trait_.clone());
                let type_parameters = self.instantiate_bounds_rs_generic_declaration(
                    lookup,
                    &declaration,
                    None,
                    &Substitution::empty(),
                );
                let subst = Substitution::new(
                    declaration
                        .generics(db)
                        .into_iter()
                        .map(|it| (it.clone(), Ty::from(it)))
                        .collect(),
                    FxIndexMap::default(),
                    declaration
                        .const_generics(db)
                        .into_iter()
                        .map(|it| (it.clone(), Const::from(it)))
                        .collect(),
                );
                let bound_trait =
                    BoundElement::with_subst(trait_.clone(), subst).substitute(&type_parameters);
                let trait_ref = TraitRef::new(self_ty.clone(), bound_trait);
                self.fulfill.register_predicate_obligation(
                    self,
                    Obligation::from_predicate(Predicate::trait_(trait_ref.clone())),
                );
                if let Some(method_call) = method_call {
                    self.register_method_refinement(method_call, trait_ref);
                }
                type_parameters
            }
            // It's possible in type-qualified UFCS paths (like `<A as Trait>::Type`) during
            // completion
            TraitImplSource::Trait(_) => Substitution::empty(),
        }
    }

    /// Convert auto-derefs, indices, etc of an expression from `Deref` and `Index` into
    /// `DerefMut` and `IndexMut` respectively.
    pub fn convert_place_derefs_to_mutable(&self, receiver: &PsiNode<RsExpr>) {
        let db = self.db;
        let mut exprs = vec![receiver.clone()];
        while let Some(next) = exprs.last().and_then(|expr| place_base(db, expr, true)) {
            exprs.push(next);
        }

        for expr in exprs.iter().rev() {
            let mut adjustments = self.adjustments.borrow_mut();
            if let Some(expr_adjustments) = adjustments.get_mut(&expr_element(expr)) {
                for adjustment in expr_adjustments.iter_mut() {
                    if let AdjustmentKind::Deref {
                        overloaded: Some(Mutability::Immutable),
                    } = adjustment.kind
                    {
                        *adjustment =
                            Adjustment::deref(adjustment.target.clone(), Some(Mutability::Mutable));
                    }
                }
            }

            let Some(base) = place_base(db, expr, false) else {
                continue;
            };
            let base = unwrap_paren_exprs(db, &base);

            let Some(base_adjustments) = adjustments.get_mut(&expr_element(&base)) else {
                continue;
            };

            for adjustment in base_adjustments.iter_mut() {
                if let (
                    AdjustmentKind::BorrowReference {
                        mutability: AutoBorrowMutability::Immutable,
                        ..
                    },
                    TyKind::Reference(target),
                ) = (&adjustment.kind, adjustment.target.kind())
                {
                    *adjustment = Adjustment::borrow_reference(TyReference {
                        mutability: Mutability::Mutable,
                        ..target.clone()
                    });
                }
            }

            let len = base_adjustments.len();
            if len >= 2
                && matches!(
                    base_adjustments[len - 2].kind,
                    AdjustmentKind::BorrowReference { .. }
                )
                && let Some(last) = base_adjustments.last_mut()
                && let (AdjustmentKind::Unsize, TyKind::Reference(target)) =
                    (&last.kind, last.target.kind())
            {
                *last = Adjustment::unsize(Ty::from(TyReference {
                    mutability: Mutability::Mutable,
                    ..target.clone()
                }));
            }
        }
    }
}

impl RsInferenceData for RsInferenceContext<'_> {
    fn get_expr_adjustments(&self, expr: &AnyRsElement) -> Vec<Adjustment> {
        self.adjustments
            .borrow()
            .get(expr)
            .cloned()
            .unwrap_or_default()
    }

    fn get_expr_type(&self, expr: &PsiNode<RsExpr>) -> Ty {
        self.expr_types
            .borrow()
            .get(expr)
            .cloned()
            .unwrap_or_else(Ty::unknown)
    }

    fn get_expected_expr_type(&self, expr: &PsiNode<RsExpr>) -> ExpectedType {
        self.expected_expr_types
            .borrow()
            .get(expr)
            .cloned()
            .unwrap_or_else(ExpectedType::unknown)
    }

    fn get_pat_type(&self, pat: &PsiNode<RsPat>) -> Ty {
        self.pat_types
            .borrow()
            .get(pat)
            .cloned()
            .unwrap_or_else(Ty::unknown)
    }

    fn get_pat_field_type(&self, pat_field: &PsiNode<RsPatField>) -> Ty {
        self.pat_field_types
            .borrow()
            .get(pat_field)
            .cloned()
            .unwrap_or_else(Ty::unknown)
    }

    fn get_resolved_path(&self, expr: &PsiNode<RsPathExpr>) -> Vec<ResolvedPath> {
        self.resolved_paths
            .borrow()
            .get(expr)
            .cloned()
            .unwrap_or_default()
    }

    fn is_overloaded_operator(&self, expr: &PsiNode<RsExpr>) -> bool {
        self.overloaded_operators
            .borrow()
            .contains(&expr_element(expr))
    }
}

struct ShallowResolver<'a, 'db> {
    ctx: &'a RsInferenceContext<'db>,
}

impl ShallowResolver<'_, '_> {
    fn shallow_resolve(&self, ty: Ty) -> Ty {
        let TyKind::Infer(infer) = ty.kind() else {
            return ty;
        };
        match infer {
            TyInfer::IntVar(var) => match self.ctx.int_unification_table.find_value(var) {
                Some(value) => Ty::integer(value),
                None => ty,
            },
            TyInfer::FloatVar(var) => match self.ctx.float_unification_table.find_value(var) {
                Some(value) => Ty::float(value),
                None => ty,
            },
            TyInfer::TyVar(var) => match self.ctx.var_unification_table.find_value(var) {
                Some(value) => self.shallow_resolve(value),
                None => ty,
            },
        }
    }
}

impl TypeFolder for ShallowResolver<'_, '_> {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        self.shallow_resolve(ty)
    }

    fn fold_const(&mut self, const_: Const) -> Const {
        match const_.kind() {
            ConstKind::InferVar(var) => self
                .ctx
                .const_unification_table
                .find_value(var)
                .unwrap_or(const_),
            _ => const_,
        }
    }
}

struct OpportunisticVarResolver<'a, 'db> {
    ctx: &'a RsInferenceContext<'db>,
}

impl TypeFolder for OpportunisticVarResolver<'_, '_> {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        if !ty.needs_infer() {
            return ty;
        }
        let res = self.ctx.shallow_resolve(&ty);
        res.super_fold_with(self)
    }

    fn fold_const(&mut self, const_: Const) -> Const {
        if !const_.has_ct_infer() {
            return const_;
        }
        let res = self.ctx.shallow_resolve(&const_);
        res.super_fold_with(self)
    }
}

struct FullTypeResolver<'a, 'db> {
    ctx: &'a RsInferenceContext<'db>,
}

impl TypeFolder for FullTypeResolver<'_, '_> {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        if !ty.needs_infer() {
            return ty;
        }
        let res = self.ctx.shallow_resolve(&ty);
        if matches!(res.kind(), TyKind::Infer(_)) {
            Ty::unknown()
        } else {
            res.super_fold_with(self)
        }
    }

    fn fold_const(&mut self, const_: Const) -> Const {
        resolve_const_var_or_unknown(self.ctx, const_)
    }
}

struct FullTypeWithOriginsResolver<'a, 'db> {
    ctx: &'a RsInferenceContext<'db>,
}

impl TypeFolder for FullTypeWithOriginsResolver<'_, '_> {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        if !ty.needs_infer() {
            return ty;
        }
        let res = self.ctx.shallow_resolve(&ty);
        match res.kind() {
            TyKind::Unknown => match ty.kind() {
                TyKind::Infer(TyInfer::TyVar(var)) => type_parameter_origin(var),
                _ => Ty::unknown(),
            },
            TyKind::Infer(TyInfer::TyVar(var)) => type_parameter_origin(var),
            TyKind::Infer(_) => Ty::unknown(),
            _ => res.super_fold_with(self),
        }
    }

    fn fold_const(&mut self, const_: Const) -> Const {
        resolve_const_var_or_unknown(self.ctx, const_)
    }
}

/// The origin of `var` if it is a type parameter, `TyUnknown` otherwise.
fn type_parameter_origin(var: &TyVar) -> Ty {
    match &var.origin {
        Some(origin) if matches!(origin.kind(), TyKind::TypeParameter(_)) => origin.clone(),
        _ => Ty::unknown(),
    }
}

fn resolve_const_var_or_unknown(ctx: &RsInferenceContext<'_>, const_: Const) -> Const {
    match const_.kind() {
        ConstKind::InferVar(var) => ctx
            .const_unification_table
            .find_value(var)
            .unwrap_or_else(Const::unknown),
        _ => const_,
    }
}

/// Checks whether a type contains a type variable unified with `root`.
struct OccursCheck<'a, 'db> {
    ctx: &'a RsInferenceContext<'db>,
    root: &'a TyVar,
}

impl TypeVisitor for OccursCheck<'_, '_> {
    fn visit_ty(&mut self, ty: &Ty) -> bool {
        match ty.kind() {
            TyKind::Infer(TyInfer::TyVar(var))
                if self.ctx.var_unification_table.find_root(var) == *self.root =>
            {
                true
            }
            _ if ty.has_ty_infer() => ty.super_visit_with(self),
            _ => false,
        }
    }
}

struct UnresolvedTypeVarsVisitor<'a, 'db> {
    ctx: &'a RsInferenceContext<'db>,
}

impl TypeVisitor for UnresolvedTypeVarsVisitor<'_, '_> {
    fn visit_ty(&mut self, ty: &Ty) -> bool {
        let resolved_ty = self.ctx.shallow_resolve(ty);
        match resolved_ty.kind() {
            TyKind::Infer(_) => true,
            _ if resolved_ty.has_ty_infer() => resolved_ty.super_visit_with(self),
            _ => false,
        }
    }
}

/// The type of the item whose default value `value` is.
fn default_parameter_value_type(
    db: &RoverDb,
    value: &PsiNode<RsDefaultParameterValue>,
) -> Option<Ty> {
    let parent = value.parent(db)?;
    let type_reference = if let Some(parameter) = parent.cast::<RsValueParameter>() {
        parameter.type_reference(db)
    } else if let Some(field) = parent.cast::<RsNamedFieldDecl>() {
        field.type_reference(db)
    } else if let Some(field) = parent.cast::<RsTupleFieldDecl>() {
        field.type_reference(db)
    } else {
        None
    };
    type_reference.map(|it| it.raw_type(db))
}

/// The code fragment whose root is `root`.
fn code_fragment(db: &RoverDb, root: &PsiNode<RsNode>) -> Option<RsCodeFragment> {
    RsCodeFragment::from_root(&root.try_syntax(db)?)
}

/// Whether `element` belongs to a real tree rather than to an in-memory copy, such as a
/// completion copy of a file or a synthetic tree.
fn is_physical_element(db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
    if element.tree_id().is_physical() {
        return true;
    }
    let Some(root) = element.try_syntax(db).map(|it| it.root()) else {
        return true;
    };
    match root.origin() {
        TreeOrigin::Physical(_)
        | TreeOrigin::MacroExpansion { .. }
        | TreeOrigin::Doctest { .. } => true,
        TreeOrigin::CodeFragment { .. } => {
            RsCodeFragment::from_root(&root).is_none_or(|fragment| fragment.is_physical())
        }
        TreeOrigin::Synthetic { .. } => false,
    }
}

/// The functions of `impl_`, including those produced by macros.
fn impl_functions(
    db: &RoverDb,
    impl_: &PsiNode<RsImplItem>,
) -> impl Iterator<Item = PsiNode<RsFunction>> {
    RsTraitOrImplExt::expanded_members(impl_, db)
        .into_iter()
        .filter_map(|it| match it {
            AnyRsAbstractable::Function(function) => Some(function),
            _ => None,
        })
}

/// The expression `expr` is a place projection of: the container of an index expression,
/// the operand of a dereference and, if `with_fields_and_parens` is set, the receiver of a
/// field access or the expression inside parentheses.
fn place_base(
    db: &RoverDb,
    expr: &PsiNode<RsExpr>,
    with_fields_and_parens: bool,
) -> Option<PsiNode<RsExpr>> {
    if let Some(index_expr) = expr.cast::<RsIndexExpr>() {
        return Some(index_expr.container_expr(db));
    }
    if let Some(unary_expr) = expr.cast::<RsUnaryExpr>() {
        return if unary_expr.is_dereference(db) {
            unary_expr.expr(db)
        } else {
            None
        };
    }
    if !with_fields_and_parens {
        return None;
    }
    if let Some(dot_expr) = expr.cast::<RsDotExpr>() {
        return if dot_expr.syntax_node(db).field_lookup().is_some() {
            dot_expr.expr(db)
        } else {
            None
        };
    }
    expr.cast::<RsParenExpr>()
        .and_then(|paren_expr| paren_expr.expr(db))
}

/// The signature of a `TyFunctionDef`, `TyFunctionPointer` or `TyClosure`.
fn fn_sig(ty: &Ty) -> Option<&FnSig> {
    match ty.kind() {
        TyKind::FunctionDef(it) => Some(&it.fn_sig),
        TyKind::FunctionPointer(it) => Some(&it.fn_sig),
        TyKind::Closure(it) => Some(&it.fn_sig),
        _ => None,
    }
}

/// Whether both types are the same primitive type, ignoring type aliases.
fn is_same_primitive(ty1: &Ty, ty2: &Ty) -> bool {
    match (ty1.kind(), ty2.kind()) {
        (TyKind::Integer(kind1, _), TyKind::Integer(kind2, _)) => kind1 == kind2,
        (TyKind::Float(kind1, _), TyKind::Float(kind2, _)) => kind1 == kind2,
        (TyKind::Never, TyKind::Never)
        | (TyKind::Unit(_), TyKind::Unit(_))
        | (TyKind::Bool(_), TyKind::Bool(_))
        | (TyKind::Char(_), TyKind::Char(_))
        | (TyKind::Str(_), TyKind::Str(_)) => true,
        _ => false,
    }
}

fn zip_cloned<T: Clone>(a: &[T], b: &[T]) -> Vec<(T, T)> {
    a.iter().cloned().zip(b.iter().cloned()).collect()
}

/// Type-system views of a generic declaration (an item with generic parameters and bounds).
pub trait TypeInferenceRsGenericDeclarationExt {
    fn generics(&self, db: &RoverDb) -> Vec<TyTypeParameter>;

    fn const_generics(&self, db: &RoverDb) -> Vec<CtConstParameter>;

    fn bounds(&self, db: &RoverDb) -> Vec<TraitRef>;

    /// The explicit predicates of the declaration and its implicit `Sized` bounds; cached
    /// until the next Rust structure or PSI change.
    fn predicates(&self, db: &RoverDb) -> Arc<[Predicate]>;
}

impl TypeInferenceRsGenericDeclarationExt for AnyRsGenericDeclaration {
    fn generics(&self, db: &RoverDb) -> Vec<TyTypeParameter> {
        self.type_parameters(db)
            .iter()
            .map(|it| TyTypeParameter::named(db, it))
            .collect()
    }

    fn const_generics(&self, db: &RoverDb) -> Vec<CtConstParameter> {
        self.const_parameters(db)
            .iter()
            .map(|it| CtConstParameter::new(db, it))
            .collect()
    }

    fn bounds(&self, db: &RoverDb) -> Vec<TraitRef> {
        self.predicates(db)
            .iter()
            .filter_map(|it| match it {
                Predicate::Trait { trait_, .. } => Some(trait_.clone()),
                _ => None,
            })
            .collect()
    }

    fn predicates(&self, db: &RoverDb) -> Arc<[Predicate]> {
        let key = CacheKey::new(PREDICATES_KEY, self.node_key());
        let deps = rust_structure_or_any_psi_modification_tracker(db, self);
        db.cached(key, deps, || Arc::from(do_get_predicates(db, self)))
    }
}

fn do_get_predicates(db: &RoverDb, declaration: &AnyRsGenericDeclaration) -> Vec<Predicate> {
    let polybounds = |bounds: Option<PsiNode<RsTypeParamBounds>>| {
        bounds.map(|it| it.polybound_list(db)).unwrap_or_default()
    };

    let bounds = declaration.type_parameters(db).into_iter().flat_map(|it| {
        let self_ty = Ty::from(TyTypeParameter::named(db, &it));
        to_predicates(db, &polybounds(it.type_param_bounds(db)), &self_ty)
    });
    let where_bounds = declaration.where_preds(db).into_iter().flat_map(|it| {
        let Some(self_ty) = it.type_reference(db).map(|it| it.raw_type(db)) else {
            return Vec::new();
        };
        to_predicates(db, &polybounds(it.type_param_bounds(db)), &self_ty)
    });
    let assoc_types: Vec<TyProjection> = match declaration {
        AnyRsGenericDeclaration::TraitItem(trait_) => {
            RsTraitOrImplExt::expanded_members(trait_, db)
                .into_iter()
                .filter_map(|it| match it {
                    AnyRsAbstractable::TypeAlias(alias) => {
                        Some(TyProjection::value_of(db, alias.with_default_subst(db)))
                    }
                    _ => None,
                })
                .collect()
        }
        _ => Vec::new(),
    };
    let assoc_type_bounds = assoc_types.iter().flat_map(|it| {
        to_predicates(
            db,
            &polybounds(it.target.element.type_param_bounds(db)),
            &Ty::from(it.clone()),
        )
    });
    let explicit_predicates: Vec<PsiPredicate> = bounds
        .chain(where_bounds)
        .chain(assoc_type_bounds)
        .collect();

    let implicit_predicates = match KnownItemsRsElementExt::known_items(declaration, db).sized(db) {
        Some(sized) => {
            let sized_bounds: FxHashSet<&Ty> = explicit_predicates
                .iter()
                .filter_map(|it| match it {
                    PsiPredicate::Unbound(self_ty) => Some(self_ty),
                    PsiPredicate::Bound(Predicate::Trait { trait_, .. })
                        if trait_.trait_.element == sized =>
                    {
                        Some(&trait_.self_ty)
                    }
                    PsiPredicate::Bound(_) => None,
                })
                .collect();
            let sized_trait = sized.with_subst(db, &[]);
            TypeInferenceRsGenericDeclarationExt::generics(declaration, db)
                .into_iter()
                .map(Ty::from)
                .chain(assoc_types.iter().cloned().map(Ty::from))
                .filter(|it| !sized_bounds.contains(it))
                .map(|it| Predicate::trait_(TraitRef::new(it, sized_trait.clone())))
                .collect()
        }
        None => Vec::new(),
    };

    explicit_predicates
        .into_iter()
        .filter_map(|it| match it {
            PsiPredicate::Bound(predicate) => Some(predicate),
            PsiPredicate::Unbound(_) => None,
        })
        .chain(implicit_predicates)
        .collect()
}

fn to_predicates(
    db: &RoverDb,
    polybounds: &[PsiNode<RsPolybound>],
    self_ty: &Ty,
) -> Vec<PsiPredicate> {
    let mut predicates = Vec::new();
    for bound in polybounds {
        if bound.relaxes_sized(db) {
            // ?Sized
            predicates.push(PsiPredicate::Unbound(self_ty.clone()));
            continue;
        }
        let Some(trait_ref) = bound.bound(db).and_then(|it| it.trait_ref(db)) else {
            continue;
        };
        let Some(bound_trait) = trait_ref.resolve_to_bound_trait(db) else {
            continue;
        };
        let constness = if bound.has_const(db) {
            BoundConstness::ConstIfConst
        } else {
            BoundConstness::NotConst
        };
        predicates.push(PsiPredicate::Bound(Predicate::Trait {
            trait_: TraitRef::new(self_ty.clone(), bound_trait),
            constness,
        }));

        let bindings = trait_ref
            .path(db)
            .map(|path| path.assoc_type_bindings(db))
            .unwrap_or_default();
        for binding in bindings {
            let Some(assoc) = binding.resolve_to_bound_assoc_type(db) else {
                continue;
            };
            let projection_ty =
                Ty::from(TyProjection::value_of_with_type(db, self_ty.clone(), assoc));
            match binding.type_reference(db) {
                // T: Iterator<Item = Foo>
                //             ~~~~~~~~~~ expands to predicate `T::Item = Foo`
                Some(type_reference) => predicates.push(PsiPredicate::Bound(Predicate::Equate {
                    ty1: projection_ty,
                    ty2: type_reference.raw_type(db),
                })),
                // T: Iterator<Item: Debug>
                //             ~~~~~~~~~~~ equivalent to `T::Item: Debug`
                None => predicates.extend(to_predicates(
                    db,
                    &binding.polybound_list(db),
                    &projection_ty,
                )),
            }
        }
    }
    predicates
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum PsiPredicate {
    Bound(Predicate),
    Unbound(Ty),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TyWithObligations<T> {
    pub value: T,
    pub obligations: Vec<Obligation>,
}

impl<T> TyWithObligations<T> {
    pub fn new(value: T) -> TyWithObligations<T> {
        TyWithObligations {
            value,
            obligations: Vec::new(),
        }
    }

    pub fn with_obligations(self, add_obligations: Vec<Obligation>) -> TyWithObligations<T> {
        let mut obligations = self.obligations;
        obligations.extend(add_obligations);
        TyWithObligations {
            value: self.value,
            obligations,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedPath {
    pub kind: ResolvedPathKind,
    pub subst: Substitution,
}

#[derive(Debug, Clone)]
pub enum ResolvedPathKind {
    Item {
        element: AnyRsElement,
        is_visible: bool,
    },
    AssocItem {
        element: AnyRsAbstractable,
        source: TraitImplSource,
    },
}

impl ResolvedPath {
    pub fn item(element: AnyRsElement, is_visible: bool) -> ResolvedPath {
        ResolvedPath {
            kind: ResolvedPathKind::Item {
                element,
                is_visible,
            },
            subst: Substitution::empty(),
        }
    }

    pub fn assoc_item(element: AnyRsAbstractable, source: TraitImplSource) -> ResolvedPath {
        ResolvedPath {
            kind: ResolvedPathKind::AssocItem { element, source },
            subst: Substitution::empty(),
        }
    }

    pub fn element(&self) -> AnyRsElement {
        match &self.kind {
            ResolvedPathKind::Item { element, .. } => element.clone(),
            ResolvedPathKind::AssocItem { element, .. } => AnyRsElement::from(element.clone()),
        }
    }

    pub fn from_scope_entry<E: ScopeEntry + Any>(
        db: &RoverDb,
        entry: &E,
        context: &AnyRsElement,
    ) -> ResolvedPath {
        let any_entry = entry as &dyn Any;
        let assoc_entry =
            any_entry.downcast_ref::<AssocItemScopeEntry>().or_else(|| {
                match any_entry.downcast_ref::<AnyScopeEntry>() {
                    Some(AnyScopeEntry::AssocItem(it)) => Some(it),
                    _ => None,
                }
            });
        if let Some(assoc_entry) = assoc_entry {
            return ResolvedPath::from_assoc_item_scope_entry(assoc_entry);
        }
        let context_mod = context
            .containing_mod(db)
            .map(AnyRsElement::from)
            .unwrap_or_else(|| context.clone());
        let is_visible = entry.is_visible_from(db, &context_mod);
        ResolvedPath::item(entry.element(), is_visible)
    }

    pub fn from_assoc_item_scope_entry(entry: &AssocItemScopeEntry) -> ResolvedPath {
        ResolvedPath::assoc_item(entry.element.clone(), entry.source.clone())
    }
}

#[derive(Debug, Clone)]
pub struct InferredMethodCallInfo {
    pub resolve_variants: Vec<MethodResolveVariant>,
    pub subst: Substitution,
    /// A `TyFunctionDef`, `TyFunctionPointer` or `TyClosure`.
    pub type_: Option<Ty>,
}

impl InferredMethodCallInfo {
    pub fn new(resolve_variants: Vec<MethodResolveVariant>) -> InferredMethodCallInfo {
        InferredMethodCallInfo {
            resolve_variants,
            subst: Substitution::empty(),
            type_: None,
        }
    }
}

impl TypeVisitable for InferredMethodCallInfo {
    fn super_visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        self.subst.visit_values(visitor) || self.type_.visit_with(visitor)
    }
}

impl TypeFoldable for InferredMethodCallInfo {
    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> InferredMethodCallInfo {
        InferredMethodCallInfo {
            resolve_variants: self.resolve_variants.clone(),
            subst: self.subst.fold_values(folder),
            type_: self
                .type_
                .as_ref()
                .map(|it| it.fold_with(folder))
                .filter(|it| {
                    matches!(
                        it.kind(),
                        TyKind::FunctionDef(_) | TyKind::FunctionPointer(_) | TyKind::Closure(_)
                    )
                }),
        }
    }
}

#[derive(Debug, Clone)]
pub struct MethodPick {
    pub element: PsiNode<RsFunction>,
    /// A type that should be unified with `Self` type of the `impl`.
    pub formal_self_ty: Ty,
    /// An actual type of `self` inside the method. Can differ from [`Self::formal_self_ty`]
    /// because of `&mut self`, etc.
    pub method_self_ty: Ty,
    pub deref_count: usize,
    pub source: TraitImplSource,
    pub deref_steps: Vec<AutoderefStep>,
    pub autoref_or_ptr_adjustment: Option<AutorefOrPtrAdjustment>,
    pub is_valid: bool,
    pub obligations: Vec<Obligation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AutorefOrPtrAdjustment {
    Autoref {
        mutability: Mutability,
        unsize: bool,
    },
    ToConstPtr,
}

impl MethodPick {
    pub fn to_method_resolve_variant(&self, db: &RoverDb) -> MethodResolveVariant {
        MethodResolveVariant {
            name: self.element.name(db).unwrap_or_default(),
            element: self.element.clone(),
            self_ty: self.formal_self_ty.clone(),
            deref_count: self.deref_count,
            source: self.source.clone(),
        }
    }

    pub fn from_with_method_self_ty(
        m: &MethodResolveVariant,
        method_self_ty: Ty,
        deref_steps: Vec<AutoderefStep>,
        autoref_or_ptr_adjustment: Option<AutorefOrPtrAdjustment>,
        obligations: Vec<Obligation>,
    ) -> MethodPick {
        MethodPick {
            element: m.element.clone(),
            formal_self_ty: m.self_ty.clone(),
            method_self_ty,
            deref_count: m.deref_count,
            source: m.source.clone(),
            deref_steps,
            autoref_or_ptr_adjustment,
            is_valid: true,
            obligations,
        }
    }

    pub fn from(m: &MethodResolveVariant) -> MethodPick {
        MethodPick {
            element: m.element.clone(),
            formal_self_ty: m.self_ty.clone(),
            method_self_ty: Ty::unknown(),
            deref_count: m.deref_count,
            source: m.source.clone(),
            deref_steps: Vec::new(),
            autoref_or_ptr_adjustment: None,
            is_valid: false,
            obligations: Vec::new(),
        }
    }
}

pub type RelateResult = Result<(), TypeError>;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TypeError {
    TypeMismatch { ty1: Ty, ty2: Ty },
    ConstMismatch { const1: Const, const2: Const },
}

pub type CoerceResult = Result<CoerceOk, TypeError>;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct CoerceOk {
    pub adjustments: Vec<Adjustment>,
    pub obligations: Vec<Obligation>,
}

pub trait TypeInferenceRelateResultExt {
    fn into_coerce_result(self) -> CoerceResult;
}

impl TypeInferenceRelateResultExt for RelateResult {
    fn into_coerce_result(self) -> CoerceResult {
        self.map(|()| CoerceOk::default())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExpectedType {
    pub ty: Ty,
    pub coercable: bool,
}

impl ExpectedType {
    pub fn new(ty: Ty) -> ExpectedType {
        ExpectedType {
            ty,
            coercable: false,
        }
    }

    pub fn unknown() -> ExpectedType {
        ExpectedType::new(Ty::unknown())
    }
}

impl TypeVisitable for ExpectedType {
    fn super_visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        self.ty.visit_with(visitor)
    }
}

impl TypeFoldable for ExpectedType {
    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> ExpectedType {
        ExpectedType {
            ty: self.ty.fold_with(folder),
            coercable: self.coercable,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TypeInferenceMarks;

impl TypeInferenceMarks {
    pub const CYCLIC_TYPE: Testmark = Testmark::new("TypeInferenceMarks.CyclicType");
    pub const RECURSIVE_PROJECTION_NORMALIZATION: Testmark =
        Testmark::new("TypeInferenceMarks.RecursiveProjectionNormalization");
    pub const QUESTION_OPERATOR: Testmark = Testmark::new("TypeInferenceMarks.QuestionOperator");
    pub const METHOD_PICK_TRAIT_SCOPE: Testmark =
        Testmark::new("TypeInferenceMarks.MethodPickTraitScope");
    pub const METHOD_PICK_TRAITS_OUT_OF_SCOPE: Testmark =
        Testmark::new("TypeInferenceMarks.MethodPickTraitsOutOfScope");
    pub const METHOD_PICK_CHECK_BOUNDS: Testmark =
        Testmark::new("TypeInferenceMarks.MethodPickCheckBounds");
    pub const METHOD_PICK_DEREF_ORDER: Testmark =
        Testmark::new("TypeInferenceMarks.MethodPickDerefOrder");
    pub const METHOD_PICK_COLLAPSE_TRAITS: Testmark =
        Testmark::new("TypeInferenceMarks.MethodPickCollapseTraits");
    pub const WINNOW_SPECIALIZATION: Testmark =
        Testmark::new("TypeInferenceMarks.WinnowSpecialization");
    pub const WINNOW_PARAM_CANDIDATE_WINS: Testmark =
        Testmark::new("TypeInferenceMarks.WinnowParamCandidateWins");
    pub const WINNOW_PARAM_CANDIDATE_LOSES: Testmark =
        Testmark::new("TypeInferenceMarks.WinnowParamCandidateLoses");
    pub const WINNOW_OBJECT_OR_PROJECTION_CANDIDATE_WINS: Testmark =
        Testmark::new("TypeInferenceMarks.WinnowObjectOrProjectionCandidateWins");
    pub const TRAIT_SELECTION_OVERFLOW: Testmark =
        Testmark::new("TypeInferenceMarks.TraitSelectionOverflow");
    pub const UNSIZE_TO_TRAIT_OBJECT: Testmark =
        Testmark::new("TypeInferenceMarks.UnsizeToTraitObject");
    pub const UNSIZE_ARRAY_TO_SLICE: Testmark =
        Testmark::new("TypeInferenceMarks.UnsizeArrayToSlice");
    pub const UNSIZE_STRUCT: Testmark = Testmark::new("TypeInferenceMarks.UnsizeStruct");
    pub const UNSIZE_TUPLE: Testmark = Testmark::new("TypeInferenceMarks.UnsizeTuple");
}
