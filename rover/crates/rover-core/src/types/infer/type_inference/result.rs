//! Inference results: adjustments, resolved paths, method picks and expected types.

use super::*;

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
