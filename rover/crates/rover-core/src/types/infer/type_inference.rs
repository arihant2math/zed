//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/infer/TypeInference.kt

use std::any::Any;
use std::cell::RefCell;
use std::sync::Arc;
use std::time::Instant;

use rover_base::openapiext::testmark::Testmark;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsExpr, RsFieldLookup, RsFunction, RsImplItem, RsMethodCall, RsPat, RsPatBinding, RsPatField,
    RsPathExpr, RsPolybound,
};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::psi::element::{AnyRsElement, AnyRsInferenceContextOwner, FromPsiNode, PsiNode};
use crate::psi::ext::{AnyRsAbstractable, AnyRsGenericDeclaration};
use crate::resolve::impl_lookup::TraitImplSource;
use crate::resolve::ref_::MethodResolveVariant;
use crate::resolve::scope_entry::ScopeEntry;
use crate::resolve::{AssocItemScopeEntry, ImplLookup, KnownItems};
use crate::types::bound_element::BoundElement;
use crate::types::consts::const_::{Const, ConstKind, CtConstParameter, CtInferVar};
use crate::types::infer::autoderef::AutoderefStep;
use crate::types::infer::fold::FoldExt;
use crate::types::infer::fulfillment::{FulfillmentContext, Obligation, Predicate};
use crate::types::infer::projection_cache::ProjectionCache;
use crate::types::infer::unify::UnificationTable;
use crate::types::regions::region::Region;
use crate::types::substitution::Substitution;
use crate::types::trait_ref::TraitRef;
use crate::types::ty::{
    AutoBorrowMutability, FloatVar, IntVar, Mutability, Ty, TyFloat, TyFunctionPointer, TyInfer,
    TyInteger, TyKind, TyPointer, TyProjection, TyReference, TyTypeParameter, TyVar, TypeFoldable,
    TypeFolder, TypeVisitable, TypeVisitor,
};
use crate::utils::rs_diagnostic::RsDiagnostic;
use crate::utils::snapshot::Snapshot;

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
    todo!()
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
        todo!()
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
        }
    }

    pub fn start_snapshot(&self) -> Box<dyn Snapshot> {
        todo!()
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
        todo!()
    }

    /// From rustc's `fix_index_builtin_expr`: Hacky hack: During type-checking, we treat *all*
    /// operators as potentially overloaded. But then, during writeback, if we observe that
    /// something like `a+b` is (known to be) operating on scalars, we clear the overload.
    fn fix_scalar_builtin_exprs(&self) {
        todo!()
    }

    fn fallback_unresolved_type_vars_if_possible(&self) {
        todo!()
    }

    fn fallback_if_possible(&self, ty: &TyInfer) {
        todo!()
    }

    fn perform_paths_refinement(&self, lookup: &ImplLookup<'db>) {
        todo!()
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
        todo!()
    }

    pub fn apply_adjustment(&self, expr: &AnyRsElement, adjustment: Adjustment) {
        self.apply_adjustments(expr, vec![adjustment]);
    }

    pub fn apply_adjustments(&self, expr: &AnyRsElement, adjustment: Vec<Adjustment>) {
        todo!()
    }

    pub fn write_overloaded_operator(&self, expr: &PsiNode<RsExpr>) {
        self.overloaded_operators
            .borrow_mut()
            .insert(expr_element(expr));
    }

    pub fn report_type_mismatch(&self, element: &AnyRsElement, expected: Ty, actual: Ty) {
        todo!()
    }

    pub fn can_combine_types(&self, ty1: &Ty, ty2: &Ty) -> bool {
        self.probe(|| self.combine_types(ty1, ty2).is_ok())
    }

    fn combine_types_if_ok(&self, ty1: &Ty, ty2: &Ty) -> bool {
        self.combine_types_if_ok_resolved(&self.shallow_resolve(ty1), &self.shallow_resolve(ty2))
    }

    fn combine_types_if_ok_resolved(&self, ty1: &Ty, ty2: &Ty) -> bool {
        todo!()
    }

    pub fn combine_types(&self, ty1: &Ty, ty2: &Ty) -> RelateResult {
        self.combine_types_resolved(&self.shallow_resolve(ty1), &self.shallow_resolve(ty2))
    }

    fn combine_types_resolved(&self, ty1: &Ty, ty2: &Ty) -> RelateResult {
        todo!()
    }

    fn combine_ty_var(&self, ty1: &TyVar, ty2: &Ty) -> RelateResult {
        todo!()
    }

    fn combine_int_or_float_var(&self, ty1: &TyInfer, ty2: &Ty) -> RelateResult {
        todo!()
    }

    pub fn combine_types_no_vars(&self, ty1: &Ty, ty2: &Ty) -> RelateResult {
        todo!()
    }

    pub fn combine_consts(&self, const1: &Const, const2: &Const) -> RelateResult {
        self.combine_consts_resolved(&self.shallow_resolve(const1), &self.shallow_resolve(const2))
    }

    fn combine_consts_resolved(&self, const1: &Const, const2: &Const) -> RelateResult {
        todo!()
    }

    fn combine_const_var(&self, const1: &CtInferVar, const2: &Const) -> RelateResult {
        todo!()
    }

    fn combine_consts_no_vars(&self, const1: &Const, const2: &Const) -> RelateResult {
        todo!()
    }

    /// `ty1` and `ty2` are `TyFunctionDef`, `TyFunctionPointer` or `TyClosure`.
    fn combine_unsafety(&self, ty1: &Ty, ty2: &Ty) -> RelateResult {
        todo!()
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
        combine: impl FnMut(&T, &T) -> RelateResult,
    ) -> RelateResult {
        todo!()
    }

    pub fn combine_trait_refs(&self, ref1: &TraitRef, ref2: &TraitRef) -> bool {
        todo!()
    }

    pub fn combine_bound_elements<T: PartialEq>(
        &self,
        be1: &BoundElement<T>,
        be2: &BoundElement<T>,
    ) -> bool {
        todo!()
    }

    pub fn try_coerce(
        &self,
        lookup: &ImplLookup<'db>,
        inferred: &Ty,
        expected: &Ty,
    ) -> CoerceResult {
        todo!()
    }

    /// `inferred` is a `TyFunctionDef` or `TyFunctionPointer`.
    fn coerce_from_safe_fn(
        &self,
        inferred: &Ty,
        expected: &TyFunctionPointer,
        adjustments: Vec<Adjustment>,
    ) -> CoerceResult {
        todo!()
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
        todo!()
    }

    fn type_var_is_sized(&self, ty: &TyVar) -> bool {
        todo!()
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
        todo!()
    }

    pub fn shallow_resolve<T: TypeFoldable>(&self, value: &T) -> T {
        value.fold_with(&mut ShallowResolver { ctx: self })
    }

    pub fn resolve_type_vars_with_obligations(&self, lookup: &ImplLookup<'db>, ty: &Ty) -> Ty {
        todo!()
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
        todo!()
    }

    /// Deeply normalize projection types. See [`Self::normalize_projection_type`].
    pub fn normalize_associated_types_in<T: TypeFoldable>(
        &self,
        lookup: &ImplLookup<'db>,
        ty: &T,
        recursion_depth: usize,
    ) -> TyWithObligations<T> {
        todo!()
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
        todo!()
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
        todo!()
    }

    /// See [`Self::opt_normalize_projection_type`].
    fn opt_normalize_projection_type_resolved(
        &self,
        lookup: &ImplLookup<'db>,
        projection_ty: &TyProjection,
        recursion_depth: usize,
    ) -> Option<TyWithObligations<Ty>> {
        todo!()
    }

    /// If there are unresolved type variables, then we need to include any subobligations that
    /// bind them, at least until those type variables are fully resolved.
    fn prune_cache_value_obligations(&self, ty: TyWithObligations<Ty>) -> TyWithObligations<Ty> {
        todo!()
    }

    fn has_unresolved_type_vars<T: TypeFoldable>(&self, ty: &T) -> bool {
        todo!()
    }

    pub fn has_resolvable_type_vars<T: TypeFoldable>(&self, ty: &T) -> bool {
        todo!()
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
        todo!()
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
        todo!()
    }

    /// Checks that `self_ty` satisfies all trait bounds of the `source`.
    pub fn can_evaluate_bounds(
        &self,
        lookup: &ImplLookup<'db>,
        source: &TraitImplSource,
        self_ty: &Ty,
    ) -> bool {
        todo!()
    }

    /// Checks that `self_ty` satisfies all trait bounds of the `impl_`.
    fn can_evaluate_bounds_rs_impl_item(
        &self,
        lookup: &ImplLookup<'db>,
        impl_: &PsiNode<RsImplItem>,
        self_ty: &Ty,
    ) -> bool {
        todo!()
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
        todo!()
    }

    /// Convert auto-derefs, indices, etc of an expression from `Deref` and `Index` into
    /// `DerefMut` and `IndexMut` respectively.
    pub fn convert_place_derefs_to_mutable(&self, receiver: &PsiNode<RsExpr>) {
        todo!()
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
        todo!()
    }
}

impl TypeFolder for ShallowResolver<'_, '_> {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        self.shallow_resolve(ty)
    }

    fn fold_const(&mut self, const_: Const) -> Const {
        todo!()
    }
}

struct OpportunisticVarResolver<'a, 'db> {
    ctx: &'a RsInferenceContext<'db>,
}

impl TypeFolder for OpportunisticVarResolver<'_, '_> {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        todo!()
    }

    fn fold_const(&mut self, const_: Const) -> Const {
        todo!()
    }
}

struct FullTypeResolver<'a, 'db> {
    ctx: &'a RsInferenceContext<'db>,
}

impl TypeFolder for FullTypeResolver<'_, '_> {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        todo!()
    }

    fn fold_const(&mut self, const_: Const) -> Const {
        todo!()
    }
}

struct FullTypeWithOriginsResolver<'a, 'db> {
    ctx: &'a RsInferenceContext<'db>,
}

impl TypeFolder for FullTypeWithOriginsResolver<'_, '_> {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        todo!()
    }

    fn fold_const(&mut self, const_: Const) -> Const {
        todo!()
    }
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
        todo!()
    }

    fn const_generics(&self, db: &RoverDb) -> Vec<CtConstParameter> {
        todo!()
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
        todo!()
    }
}

fn do_get_predicates(db: &RoverDb, declaration: &AnyRsGenericDeclaration) -> Vec<Predicate> {
    todo!()
}

fn to_predicates(
    db: &RoverDb,
    polybounds: &[PsiNode<RsPolybound>],
    self_ty: &Ty,
) -> Vec<PsiPredicate> {
    todo!()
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
        todo!()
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
        todo!()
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
