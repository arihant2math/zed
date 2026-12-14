//! Type unification and coercion.

use super::*;

impl<'db> RsInferenceContext<'db> {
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
                if object1.has_same_auto_traits(self.db, object2)
                    && match (
                        object1.principal_trait(self.db),
                        object2.principal_trait(self.db),
                    ) {
                        (Some(trait1), Some(trait2)) => {
                            self.combine_bound_elements(trait1, trait2)
                        }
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
