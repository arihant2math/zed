//! Lookup of impls and traits implemented for a type.

use super::*;

/// A cheap conservative approximation of `combine_types(formal, actual)` that needs neither an
/// inference context nor normalization: `false` only if the types can't be unified whatever
/// the type parameters, projections and inference variables in them turn out to be.
pub(super) fn may_unify_types(formal: &Ty, actual: &Ty) -> bool {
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
pub(super) fn may_unify_substs(formal: &Substitution, actual: &Substitution) -> bool {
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

    pub(super) fn process_ty_fingerprints_with_aliases(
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

    pub(super) fn find_potential_impls(&self, tyf: &TyFingerprint) -> Rc<[Arc<RsCachedImplItem>]> {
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
}

/// The impls expanded from macro calls in the function (or injected file) `element`. Impls
/// expanded from macro calls inside function bodies are not indexed, so they have to be
/// collected manually to be taken into account during type inference.
pub(super) fn impls_from_nested_macros(
    db: &RoverDb,
    element: &AnyRsElement,
) -> Arc<ImplsByFingerprint> {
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
