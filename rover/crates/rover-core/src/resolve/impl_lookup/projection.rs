//! Deref, projections, overloaded operators and callable types.

use rover_cargo::util::AutoInjectedCrates;

use super::*;

impl<'db> ImplLookup<'db> {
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

    /// `<operand_type as Trait>::Output` where `Trait` is the core trait with the given lang item
    /// (`not` or `neg`).
    pub fn find_unary_op_output_type(
        &self,
        operand_type: &Ty,
        trait_lang_item: &str,
    ) -> Option<TyWithObligations<Ty>> {
        let db = self.0.db;
        let trait_: PsiNode<RsTraitItem> =
            self.0
                .items
                .find_lang_item(db, trait_lang_item, AutoInjectedCrates::CORE)?;
        let output = trait_.find_associated_type(db, "Output")?;
        self.select_projection_trait_and_output(&(trait_, output), operand_type, &[])
            .ok()
            .flatten()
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
            TyKind::Projection(projection) => self
                .lookup_assoc_type_in_bounds(
                    &self.get_env_bound_transitively_for(self_ty),
                    &res.impl_,
                    assoc_type,
                )
                .or_else(|| {
                    self.lookup_assoc_type_in_bounds(
                        &self.projection_bounds(projection, self_ty),
                        &res.impl_,
                        assoc_type,
                    )
                })
                .or_else(|| self.lookup_assoc_type_in_selection(res, assoc_type)),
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

    /// The bounds that the trait of `projection` declares on its associated type, with their
    /// super traits, for the projected type `self_ty`.
    fn projection_bounds(
        &self,
        projection: &TyProjection,
        self_ty: &Ty,
    ) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        let db = self.0.db;
        let ctx = self.ctx();
        let subst = projection_subst(projection);
        let bounds = AnyRsGenericDeclaration::from(projection.trait_.element.clone())
            .bounds(db)
            .into_iter()
            .filter(|it| {
                ctx.probe(|| ctx.combine_types(&it.self_ty.substitute(&subst), self_ty))
                    .is_ok()
            })
            .flat_map(|it| it.flatten_hierarchy(db))
            .map(|it| it.trait_.substitute(&subst));
        distinct(bounds)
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

fn with_obligations<T>(value: T, obligations: Vec<Obligation>) -> TyWithObligations<T> {
    TyWithObligations { value, obligations }
}
