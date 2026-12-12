//! Inference of path expressions and instantiation of generic paths.

use super::*;

impl<'a, 'db> RsTypeInferenceWalker<'a, 'db> {
    pub(super) fn infer_path_expr_type(&mut self, expr: &PsiNode<RsPathExpr>) -> Ty {
        let db = self.db();
        let Some(path) = expr.path(db) else {
            return Ty::unknown();
        };
        let resolve_variants = self.resolve_path_raw(&path);
        let context = any_element(expr);

        let all_assoc = resolve_variants
            .iter()
            .all(|it| matches!(it, AnyScopeEntry::AssocItem(_)));
        let filtered_variants = if all_assoc {
            let assoc_variants = resolve_variants
                .into_iter()
                .filter_map(|it| match it {
                    AnyScopeEntry::AssocItem(it) => Some(it),
                    _ => None,
                })
                .collect();
            let variants = self.filter_assoc_items(assoc_variants, &context);
            let fn_variants: Vec<PsiNode<RsFunction>> = variants
                .iter()
                .filter_map(|it| it.element.cast::<PsiNode<RsFunction>>())
                .collect();
            if variants.len() > 1
                && fn_variants.len() == variants.len()
                && path.path(db).is_some()
                && let Some(resolved) = self.collapse_to_trait(&fn_variants)
                && let RsAbstractableOwner::Trait(trait_) = resolved.owner(db)
            {
                self.ctx.write_path(
                    expr,
                    variants
                        .iter()
                        .map(ResolvedPath::from_assoc_item_scope_entry)
                        .collect(),
                );
                let bound_variants: Vec<BoundElement<AnyRsGenericDeclaration>> = variants
                    .iter()
                    .filter_map(|it| {
                        it.element
                            .cast::<AnyRsGenericDeclaration>()
                            .map(|decl| BoundElement::with_subst(decl, it.subst.clone()))
                    })
                    .collect();
                let subst = self.collapse_subst(&resolved, &bound_variants);
                let scope_entry = AssocItemScopeEntry {
                    element: AnyRsAbstractable::from(resolved.clone()),
                    subst,
                    source: TraitImplSource::Collapsed(trait_),
                    ..variants[0].clone()
                };
                return self.instantiate_path(&AnyRsElement::from(resolved), &scope_entry, expr);
            }
            variants.into_iter().map(AnyScopeEntry::AssocItem).collect()
        } else {
            resolve_variants
        };

        let resolved_paths = filtered_variants
            .iter()
            .map(|it| match it {
                AnyScopeEntry::AssocItem(it) => ResolvedPath::from_assoc_item_scope_entry(it),
                AnyScopeEntry::Simple(it) => ResolvedPath::from_scope_entry(db, it, &context),
                AnyScopeEntry::WithVisibility(it) => {
                    ResolvedPath::from_scope_entry(db, it, &context)
                }
            })
            .collect();
        self.ctx.write_path(expr, resolved_paths);

        let [first] = filtered_variants.as_slice() else {
            return Ty::unknown();
        };
        self.instantiate_path(&first.element(), first, expr)
    }

    /// The resolve variants of a path in an expression, including associated items.
    fn resolve_path_raw(&self, path: &PsiNode<RsPath>) -> Vec<AnyScopeEntry> {
        let db = self.db();
        let name = RsReferenceElementBase::reference_name(path, db);
        collect_resolve_variants_as_scope_entries(db, name.as_deref(), |processor| {
            process_path_resolve_variants(db, Some(self.lookup), path, false, true, processor)
        })
    }

    /// This works for `String::from` where multiple impls of `From` trait found for `String`.
    pub(super) fn collapse_to_trait(
        &self,
        elements: &[PsiNode<RsFunction>],
    ) -> Option<PsiNode<RsFunction>> {
        let db = self.db();
        if elements.len() <= 1 {
            return None;
        }

        let traits: Vec<PsiNode<RsTraitItem>> = elements
            .iter()
            .filter_map(|it| match it.owner(db) {
                RsAbstractableOwner::Impl { impl_, .. } => {
                    impl_.trait_ref(db).and_then(|it| it.resolve_to_trait(db))
                }
                RsAbstractableOwner::Trait(trait_) => Some(trait_),
                _ => None,
            })
            .collect();

        if traits.len() == elements.len() && traits.iter().all(|it| *it == traits[0]) {
            let fn_name = elements[0].name(db);
            let functions = traits[0].expanded_members(db).functions();
            return single_or_none(functions.into_iter().filter(|it| it.name(db) == fn_name));
        }

        None
    }

    /// See test `test type arguments remap on collapse to trait`.
    fn collapse_subst(
        &self,
        parent_fn: &PsiNode<RsFunction>,
        variants: &[BoundElement<AnyRsGenericDeclaration>],
    ) -> Substitution {
        let db = self.db();
        let parent_fn = AnyRsGenericDeclaration::from(parent_fn.clone());

        let generics = parent_fn.generics(db);
        let mut type_subst: FxIndexMap<TyTypeParameter, Ty> = FxIndexMap::default();
        for function in variants {
            for (key, new_value) in generics.iter().zip(function.positional_type_arguments(db)) {
                let value = match type_subst.get(key) {
                    Some(old_value) if *old_value != new_value => {
                        TyInfer::ty_var(Some(Ty::from(key.clone())))
                    }
                    _ => new_value,
                };
                type_subst.insert(key.clone(), value);
            }
        }
        if let Some(self_ty) = variants
            .first()
            .and_then(|it| it.subst.get_ty_type_parameter(&TyTypeParameter::self_()))
        {
            type_subst.insert(TyTypeParameter::self_(), self_ty.clone());
        }

        let const_generics = parent_fn.const_generics(db);
        let mut const_subst = FxIndexMap::default();
        for function in variants {
            for (key, new_value) in const_generics
                .iter()
                .zip(function.positional_const_arguments(db))
            {
                let value = match const_subst.get(key) {
                    Some(old_value) if *old_value != new_value => {
                        Const::from(CtInferVar::new(Some(Const::from(key.clone()))))
                    }
                    _ => new_value,
                };
                const_subst.insert(key.clone(), value);
            }
        }

        // TODO: remap lifetimes
        Substitution::new(type_subst, FxIndexMap::default(), const_subst)
    }

    fn instantiate_path<E: ScopeEntry + Any>(
        &mut self,
        element: &AnyRsElement,
        scope_entry: &E,
        path_expr: &PsiNode<RsPathExpr>,
    ) -> Ty {
        let db = self.db();
        if let Some(impl_) = element.cast::<PsiNode<RsImplItem>>() {
            let impl_for_ty = impl_
                .type_reference(db)
                .map(|it| self.normalize_associated_types_in(&it.raw_type(db)))
                .unwrap_or_else(Ty::unknown);
            let item = match impl_for_ty.kind() {
                TyKind::Adt(adt) => AnyRsFieldsOwner::from_psi_node(adt.item.psi()),
                _ => None,
            };
            let ty = match item.and_then(|item| item.tuple_fields(db).map(|it| (item, it))) {
                Some((item, tuple_fields)) => self
                    .callable_ty(&tuple_fields, impl_for_ty.clone(), &item)
                    .substitute(&impl_for_ty.type_parameter_values(db)),
                None => impl_for_ty,
            };
            return self.normalize_associated_types_deeply(&ty);
        }

        let Some(path) = path_expr.path(db) else {
            return Ty::unknown();
        };

        let generic_declaration = element.cast::<AnyRsGenericDeclaration>();
        if let Some(declaration) = &generic_declaration {
            self.infer_const_argument_types(
                &declaration.const_parameters(db),
                &path.const_arguments(db),
            );
        }

        // `None::<u8>`: the arguments of a variant segment are those of its enum
        let generics_owner = match element.cast::<PsiNode<RsEnumVariant>>() {
            Some(variant) if path.syntax_node(db).type_argument_list().is_some() => {
                AnyRsElement::from(variant.parent_enum(db))
            }
            _ => element.clone(),
        };
        let subst = TyLowering::lower_path_generics(
            db,
            &path,
            generics_owner,
            scope_entry.subst(),
            &PathExprResolver::from_context(self.ctx),
            FxHashMap::default(),
        )
        .subst;

        let assoc_entry = as_assoc_item_scope_entry(scope_entry);
        let abstractable = element.cast::<AnyRsAbstractable>();
        let type_parameters = if let (Some(scope_entry), Some(abstractable)) =
            (assoc_entry, abstractable)
        {
            let (type_parameters, self_ty) = match abstractable.owner(db) {
                RsAbstractableOwner::Impl { impl_, .. } => {
                    let type_parameters = self.instantiate_bounds(&impl_.clone().into());
                    let self_ty = impl_
                        .type_reference(db)
                        .map(|it| it.raw_type(db).substitute(&type_parameters))
                        .unwrap_or_else(Ty::unknown);
                    if let Some(it) = subst.get_ty_type_parameter(&TyTypeParameter::self_()) {
                        let _ = self.ctx.combine_types(&self_ty, it);
                    }
                    (type_parameters, Some(self_ty))
                }
                RsAbstractableOwner::Trait(trait_) => {
                    let trait_declaration = AnyRsGenericDeclaration::from(trait_.clone());
                    let type_parameters = self.instantiate_bounds(&trait_declaration);
                    // UFCS - add predicate `Self : Trait<Args>`
                    let self_ty = subst
                        .get_ty_type_parameter(&TyTypeParameter::self_())
                        .cloned()
                        .unwrap_or_else(|| self.ctx.type_var_for_param(TyTypeParameter::self_()));
                    let new_subst = Substitution::new(
                        trait_declaration
                            .generics(db)
                            .into_iter()
                            .map(|it| (it.clone(), Ty::from(it)))
                            .collect(),
                        FxIndexMap::default(),
                        trait_declaration
                            .const_generics(db)
                            .into_iter()
                            .map(|it| (it.clone(), Const::from(it)))
                            .collect(),
                    );
                    let bound_trait =
                        BoundElement::with_subst(trait_, new_subst).substitute(&type_parameters);
                    let trait_ref = TraitRef::new(self_ty.clone(), bound_trait);
                    self.ctx.fulfill.register_predicate_obligation(
                        self.ctx,
                        Obligation::from_predicate(Predicate::trait_(trait_ref.clone())),
                    );
                    if matches!(
                        scope_entry.source,
                        TraitImplSource::Trait(_) | TraitImplSource::Collapsed(_)
                    ) {
                        self.ctx.register_path_refinement(path_expr, trait_ref);
                    }
                    (type_parameters, Some(self_ty))
                }
                _ => (Substitution::empty(), None),
            };

            match &generic_declaration {
                Some(declaration) => self.ctx.instantiate_bounds_rs_generic_declaration(
                    self.lookup,
                    declaration,
                    self_ty,
                    &type_parameters,
                ),
                None => type_parameters,
            }
        } else if let Some(variant) = element.cast::<PsiNode<RsEnumVariant>>() {
            self.instantiate_bounds(&variant.parent_enum(db).into())
        } else if let Some(declaration) = &generic_declaration {
            self.instantiate_bounds(declaration)
        } else {
            Substitution::empty()
        };

        self.unify_subst(&subst, &type_parameters);

        self.ctx
            .write_path_subst(path_expr, type_parameters.clone());

        let ty = if let Some(binding) = element.cast::<PsiNode<RsPatBinding>>() {
            self.ctx.get_binding_type(db, &binding)
        } else if let Some(declaration) = element.cast::<AnyRsTypeDeclarationElement>() {
            declaration.declared_type(db)
        } else if let Some(variant) = element.cast::<PsiNode<RsEnumVariant>>() {
            variant.parent_enum(db).declared_type(db)
        } else if let Some(function) = element.cast::<PsiNode<RsFunction>>() {
            Ty::from(TypeInferenceWalkerRsFunctionExt::type_(&function, db))
        } else if let Some(constant) = element.cast::<PsiNode<RsConstant>>() {
            raw_type_or_unknown(db, constant.type_reference(db))
        } else if let Some(parameter) = element.cast::<PsiNode<RsConstParameter>>() {
            raw_type_or_unknown(db, parameter.type_reference(db))
        } else if let Some(parameter) = element.cast::<PsiNode<RsSelfParameter>>() {
            parameter.type_of_value(db)
        } else {
            return Ty::unknown();
        };
        let ty = match element
            .cast::<AnyRsFieldsOwner>()
            .and_then(|item| item.tuple_fields(db).map(|it| (item, it)))
        {
            Some((item, tuple_fields)) => self.callable_ty(&tuple_fields, ty, &item),
            None => ty,
        };
        self.normalize_associated_types_deeply(&ty.substitute(&type_parameters))
    }

    /// The type of a tuple struct or tuple enum variant constructor, treated as a function.
    fn callable_ty(
        &self,
        tuple_fields: &PsiNode<RsTupleFields>,
        impl_for_ty: Ty,
        item: &AnyRsFieldsOwner,
    ) -> Ty {
        let db = self.db();
        let param_types = tuple_fields
            .tuple_field_decl_list(db)
            .into_iter()
            .map(|it| raw_type_or_unknown(db, it.type_reference(db)))
            .collect();
        let fn_sig = FnSig::new(param_types, impl_for_ty, Unsafety::Normal);
        let callable = match item {
            AnyRsFieldsOwner::EnumVariant(variant) => RsCallable::EnumVariant(variant.clone()),
            AnyRsFieldsOwner::StructItem(struct_) => RsCallable::StructItem(struct_.clone()),
        };
        Ty::from(TyFunctionDef::new(callable, fn_sig))
    }

    pub(super) fn normalize_associated_types_in<T: TypeFoldable>(&self, ty: &T) -> T {
        let normalized = self.ctx.normalize_associated_types_in(self.lookup, ty, 0);
        self.ctx
            .fulfill
            .register_predicate_obligations(self.ctx, normalized.obligations);
        normalized.value
    }

    pub(super) fn normalize_associated_types_deeply(&self, ty: &Ty) -> Ty {
        ty.fold_with(&mut AssociatedTypeNormalizer { walker: self })
    }

    pub(super) fn instantiate_bounds(&self, declaration: &AnyRsGenericDeclaration) -> Substitution {
        self.ctx.instantiate_bounds_rs_generic_declaration(
            self.lookup,
            declaration,
            None,
            &Substitution::empty(),
        )
    }

    pub(super) fn unify_subst(&self, subst1: &Substitution, subst2: &Substitution) {
        for (key, value1) in subst1.type_subst.iter() {
            if let Some(value2) = subst2.get_ty_type_parameter(key)
                && *key != TyTypeParameter::self_()
                && !matches!(value1.kind(), TyKind::TypeParameter(_) | TyKind::Unknown)
            {
                let _ = self.ctx.combine_types(value2, value1);
            }
        }
        for (key, const1) in subst1.const_subst.iter() {
            if let Some(const2) = subst2.get_ct_const_parameter(key)
                && !matches!(
                    const1.kind(),
                    ConstKind::ConstParameter(_) | ConstKind::Unknown
                )
            {
                let _ = self.ctx.combine_consts(const2, const1);
            }
        }
        // TODO take into account the lifetimes
    }
}

/// Normalizes the associated types of every type it folds.
struct AssociatedTypeNormalizer<'w, 'a, 'db> {
    walker: &'w RsTypeInferenceWalker<'a, 'db>,
}

impl TypeFolder for AssociatedTypeNormalizer<'_, '_, '_> {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        self.walker.normalize_associated_types_in(&ty)
    }
}

/// The associated item scope entry `entry` is, if it is one.
fn as_assoc_item_scope_entry<E: Any>(entry: &E) -> Option<&AssocItemScopeEntry> {
    let entry: &dyn Any = entry;
    entry.downcast_ref::<AssocItemScopeEntry>().or_else(|| {
        match entry.downcast_ref::<AnyScopeEntry>() {
            Some(AnyScopeEntry::AssocItem(it)) => Some(it),
            _ => None,
        }
    })
}

/// The only item of `iter`, `None` if it is empty or has more than one item.
pub(super) fn single_or_none<T>(mut iter: impl Iterator<Item = T>) -> Option<T> {
    let first = iter.next()?;
    iter.next().is_none().then_some(first)
}
