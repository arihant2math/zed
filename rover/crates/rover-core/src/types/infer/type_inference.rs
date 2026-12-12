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

mod combine;
mod normalize;
mod predicates;
mod resolve_vars;
mod result;

pub use self::combine::{
    CoerceOk, CoerceResult, RelateResult, TypeError, TypeInferenceRelateResultExt,
};
pub use self::normalize::TyWithObligations;
pub use self::predicates::TypeInferenceRsGenericDeclarationExt;
pub use self::result::{
    Adjustment, AdjustmentKind, AutorefOrPtrAdjustment, ExpectedType, InferredMethodCallInfo,
    MethodPick, ResolvedPath, ResolvedPathKind, RsInferenceData, RsInferenceResult,
};

use self::resolve_vars::FullTypeWithOriginsResolver;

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

/// The expression as an element, the key of the adjustments and overloaded operators.
fn expr_element(expr: &PsiNode<RsExpr>) -> AnyRsElement {
    AnyRsElement::from_psi_node(expr.upcast())
        .expect("invariant: every expression is an AnyRsElement")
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
