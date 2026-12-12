//! Associated type normalization and bound instantiation.

use super::*;

impl<'db> RsInferenceContext<'db> {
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
