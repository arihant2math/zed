//! Assembly of selection candidates: impls, bounds, builtin and auto traits.

use super::*;

impl<'db> ImplLookup<'db> {
    // https://github.com/rust-lang/rust/blob/3a90bedb332d/compiler/rustc_trait_selection/src/traits/select/candidate_assembly.rs#L242
    pub(super) fn assemble_candidates(
        &self,
        ref_: &TraitRef,
        recursion_depth: usize,
    ) -> SelectionCandidateSet {
        let db = self.0.db;
        let items = &self.0.items;
        let mut candidates = SelectionCandidateSet::default();
        let trait_ = &ref_.trait_.element;
        if is_item(items.copy(db), trait_) {
            self.assemble_candidates_from_impls(ref_, &mut candidates, recursion_depth);
            self.assemble_builtin_bound_candidates(
                self.copy_clone_conditions(&ref_.self_ty),
                &mut candidates,
            );
        } else if is_item(items.sized(db), trait_) {
            self.assemble_builtin_bound_candidates(self.sized_conditions(ref_), &mut candidates);
        } else if is_item(items.unsize(db), trait_) {
            self.assemble_candidates_for_unsizing(ref_, &mut candidates);
        } else if is_item(items.destruct(db), trait_)
            || is_item(items.meta_sized(db), trait_)
            || is_item(items.pointee_sized(db), trait_)
        {
            candidates
                .list
                .push(SelectionCandidate::ConstDestructCandidate);
        } else {
            if is_item(items.clone(db), trait_) {
                self.assemble_builtin_bound_candidates(
                    self.copy_clone_conditions(&ref_.self_ty),
                    &mut candidates,
                );
            }
            self.assemble_fn_pointer_candidates(ref_, &mut candidates);
            self.assemble_candidates_from_impls(ref_, &mut candidates, recursion_depth);
            self.assemble_candidates_from_object_ty(ref_, &mut candidates);
        }

        self.assemble_candidates_from_projected_tys(ref_, &mut candidates);
        self.assemble_candidates_from_caller_bounds(ref_, &mut candidates);

        // Auto implementations have lower priority, so a default is only considered if there
        // is no other impl that can apply. Note that `candidates.list` also contains negative
        // impls like `impl !Sync for Foo {}`
        if candidates.list.is_empty() && trait_.is_auto(db) {
            self.assemble_candidates_from_auto_impls(ref_, &mut candidates);
        }

        candidates
    }

    fn assemble_builtin_bound_candidates(
        &self,
        conditions: BuiltinImplConditions,
        candidates: &mut SelectionCandidateSet,
    ) {
        match conditions {
            BuiltinImplConditions::Where(nested) => {
                candidates.list.push(SelectionCandidate::BuiltinCandidate {
                    has_nested: !nested.is_empty(),
                });
            }
            BuiltinImplConditions::None => {}
            BuiltinImplConditions::Ambiguous => candidates.ambiguous = true,
        }
    }

    // https://github.com/rust-lang/rust/blob/3a90bedb332d/compiler/rustc_trait_selection/src/traits/select/mod.rs#L1820
    pub(super) fn copy_clone_conditions(&self, self_ty: &Ty) -> BuiltinImplConditions {
        match self_ty.kind() {
            TyKind::Infer(TyInfer::IntVar(_) | TyInfer::FloatVar(_))
            | TyKind::FunctionDef(_)
            | TyKind::FunctionPointer(_)
            | TyKind::Closure(_)
            | TyKind::Unknown
            | TyKind::Unit(_) => BuiltinImplConditions::Where(Vec::new()),
            // Implementations are provided in libcore
            TyKind::Integer(..)
            | TyKind::Float(..)
            | TyKind::Bool(_)
            | TyKind::Char(_)
            | TyKind::Pointer(_)
            | TyKind::Never
            | TyKind::Reference(_)
            | TyKind::Array(_) => BuiltinImplConditions::None,
            TyKind::Tuple(tuple) => BuiltinImplConditions::Where(tuple.types.clone()),
            _ => BuiltinImplConditions::None,
        }
    }

    pub(super) fn sized_conditions(&self, ref_: &TraitRef) -> BuiltinImplConditions {
        let self_ty = &ref_.self_ty;
        match self_ty.kind() {
            TyKind::Infer(TyInfer::IntVar(_) | TyInfer::FloatVar(_))
            | TyKind::Integer(..)
            | TyKind::Float(..)
            | TyKind::Bool(_)
            | TyKind::FunctionDef(_)
            | TyKind::FunctionPointer(_)
            | TyKind::Closure(_)
            | TyKind::Pointer(_)
            | TyKind::Reference(_)
            | TyKind::Char(_)
            | TyKind::Array(_)
            | TyKind::Never
            | TyKind::Unit(_)
            | TyKind::Unknown => BuiltinImplConditions::Where(Vec::new()),
            TyKind::Str(_) | TyKind::Slice(_) | TyKind::TraitObject(_) => {
                BuiltinImplConditions::None
            }
            TyKind::Tuple(tuple) => {
                BuiltinImplConditions::Where(tuple.types.last().cloned().into_iter().collect())
            }
            TyKind::Adt(_) => {
                BuiltinImplConditions::Where(self_ty.struct_tail(self.0.db).into_iter().collect())
            }
            TyKind::Projection(_) | TyKind::TypeParameter(_) | TyKind::Anon(_) => {
                BuiltinImplConditions::None
            }
            TyKind::Infer(TyInfer::TyVar(_)) => BuiltinImplConditions::Ambiguous,
            _ => BuiltinImplConditions::None,
        }
    }

    fn assemble_fn_pointer_candidates(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
    ) {
        let matching = self
            .get_ty_function_impls(&ref_.self_ty)
            .into_iter()
            .filter(|be| self.is_matching_fn_impl(be, ref_))
            .count();
        candidates
            .list
            .extend((0..matching).map(|_| SelectionCandidate::FnPointerCandidate));
    }

    /// Whether `be`, one of [`ImplLookup::get_ty_function_impls`], can be the impl of `ref_`.
    pub(super) fn is_matching_fn_impl(
        &self,
        be: &BoundElement<PsiNode<RsTraitItem>>,
        ref_: &TraitRef,
    ) -> bool {
        let ctx = self.ctx();
        be.element == ref_.trait_.element
            && ctx.probe(|| {
                ctx.combine_type_pairs(&be.subst.zip_type_values(&ref_.trait_.subst))
                    .is_ok()
                    && ctx
                        .combine_const_pairs(&be.subst.zip_const_values(&ref_.trait_.subst))
                        .is_ok()
            })
    }

    pub(super) fn get_ty_function_impls(&self, ty: &Ty) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        let db = self.0.db;
        let Some(sig) = fn_sig(ty) else {
            return Vec::new();
        };
        let args = if sig.param_types.is_empty() {
            Ty::unit()
        } else {
            Ty::from(TyTuple::new(sig.param_types.clone()))
        };
        let mut assoc = FxIndexMap::default();
        if let Some(fn_once_output) = self.fn_once_output() {
            assoc.insert(fn_once_output.clone(), sig.ret_type.clone());
        }
        // Like in rustc, functions and closures returning futures implement `AsyncFn*`.
        let mut async_assoc = FxIndexMap::default();
        if let Some(assoc_types) = self.async_fn_assoc_types()
            && let Some(output) = self.anon_future_output(&sig.ret_type)
        {
            async_assoc.insert(assoc_types.output.clone(), output);
            for future in [&assoc_types.call_once_future, &assoc_types.call_ref_future]
                .into_iter()
                .flatten()
            {
                async_assoc.insert(future.clone(), sig.ret_type.clone());
            }
        }
        let async_fn_traits = if async_assoc.is_empty() {
            &[][..]
        } else {
            &self.0.async_fn_traits[..]
        };
        let bound = |trait_: &PsiNode<RsTraitItem>, assoc: &FxIndexMap<_, _>| {
            let bound = trait_.with_subst(db, std::slice::from_ref(&args));
            BoundElement::with_subst_and_assoc(bound.element, bound.subst, assoc.clone())
        };
        self.0
            .fn_traits
            .iter()
            .map(|it| bound(it, &assoc))
            .chain(async_fn_traits.iter().map(|it| bound(it, &async_assoc)))
            .chain(
                [self.0.items.clone(db), self.0.items.copy(db)]
                    .into_iter()
                    .flatten()
                    .map(BoundElement::new),
            )
            .collect()
    }

    fn assemble_candidates_from_object_ty(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
    ) {
        if let TyKind::TraitObject(trait_object) = ref_.self_ty.kind()
            && trait_object
                .get_trait_bounds_transitively(self.0.db)
                .iter()
                .any(|it| it.element == ref_.trait_.element)
        {
            candidates.list.push(SelectionCandidate::ObjectCandidate);
        }
    }

    fn assemble_candidates_from_projected_tys(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
    ) {
        let db = self.0.db;
        let ctx = self.ctx();
        let self_ty = &ref_.self_ty;
        if let TyKind::Projection(projection) = self_ty.kind() {
            let subst = projection_subst(projection);
            let bounds = AnyRsGenericDeclaration::from(projection.trait_.element.clone())
                .bounds(db)
                .into_iter()
                .filter(|it| {
                    ctx.probe(|| ctx.combine_types(&it.self_ty.substitute(&subst), self_ty))
                        .is_ok()
                })
                .flat_map(|it| it.trait_.get_flatten_hierarchy(db, None));
            for bound in distinct(bounds) {
                if ctx.probe(|| ctx.combine_bound_elements(&bound.substitute(&subst), &ref_.trait_))
                {
                    candidates
                        .list
                        .push(SelectionCandidate::ProjectionCandidate { bound });
                }
            }
        }
        if let TyKind::Anon(anon) = self_ty.kind()
            && anon
                .get_trait_bounds_transitively(db)
                .iter()
                .any(|it| it.element == ref_.trait_.element)
        {
            candidates.list.push(SelectionCandidate::ObjectCandidate);
        }
    }

    fn assemble_candidates_from_caller_bounds(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
    ) {
        let ctx = self.ctx();
        candidates.list.extend(
            self.get_env_bound_transitively_for(&ref_.self_ty)
                .into_iter()
                .filter(|it| ctx.probe(|| ctx.combine_bound_elements(it, &ref_.trait_)))
                .map(|bound| SelectionCandidate::ParamCandidate { bound }),
        );
    }

    fn assemble_candidates_from_impls(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
        recursion_depth: usize,
    ) {
        self.assemble_derived_candidates(ref_, candidates);
        self.process_candidates_from_impls(ref_, recursion_depth, &mut |it| {
            candidates.list.push(it);
            false
        });
    }

    fn process_candidates_from_impls(
        &self,
        ref_: &TraitRef,
        recursion_depth: usize,
        processor: &mut dyn FnMut(SelectionCandidate) -> bool,
    ) -> bool {
        self.process_ty_fingerprints_with_aliases(&ref_.self_ty, &mut |tyf| {
            self.assemble_impl_candidates_without_aliases(ref_, tyf, recursion_depth, processor)
        })
    }

    fn assemble_impl_candidates_without_aliases(
        &self,
        ref_: &TraitRef,
        tyf: &TyFingerprint,
        recursion_depth: usize,
        processor: &mut dyn FnMut(SelectionCandidate) -> bool,
    ) -> bool {
        self.find_potential_impls(tyf).iter().any(|it| {
            self.try_select_candidate(it, ref_, recursion_depth)
                .is_some_and(&mut *processor)
        })
    }

    fn try_select_candidate(
        &self,
        cached_impl: &RsCachedImplItem,
        ref_: &TraitRef,
        recursion_depth: usize,
    ) -> Option<SelectionCandidate> {
        let db = self.0.db;
        let formal_trait_ref = cached_impl.implemented_trait(db)?;
        if formal_trait_ref.element != ref_.trait_.element {
            return None;
        }
        let (formal_self_ty, generics, const_generics) = cached_impl.type_and_generics(db)?;
        // Normalizing the impl header can trigger nested selections, so the impls that
        // structurally can't match are rejected first
        if !may_unify_types(formal_self_ty, &ref_.self_ty)
            || !may_unify_substs(&formal_trait_ref.subst, &ref_.trait_.subst)
        {
            return None;
        }
        let ctx = self.ctx();
        let probe = ctx.probe(|| {
            let (_, impl_trait_ref, _) = prepare_subst_and_trait_ref_raw(
                ctx,
                self,
                generics,
                const_generics,
                formal_self_ty,
                &formal_trait_ref,
                recursion_depth + 1,
            );
            ctx.combine_trait_refs(&impl_trait_ref, ref_)
        });
        if !probe {
            return None;
        }
        Some(SelectionCandidate::ImplCandidate(
            ImplCandidate::ExplicitImpl(ImplCandidateExplicitImpl {
                impl_: cached_impl.impl_.clone(),
                formal_self_ty: formal_self_ty.clone(),
                formal_trait: formal_trait_ref,
                is_negative_impl: cached_impl.is_negative_impl,
            }),
        ))
    }

    fn assemble_derived_candidates(&self, ref_: &TraitRef, candidates: &mut SelectionCandidateSet) {
        let db = self.0.db;
        let ctx = self.ctx();
        let items = &self.0.items;
        let TyKind::Adt(adt) = ref_.self_ty.kind() else {
            return;
        };
        let derived = adt
            .item
            .derived_traits(db)
            .into_iter()
            // Only std traits are selected because they are surely resolved correctly
            .filter(|it| it.is_known_derivable(db))
            .filter(|it| *it == ref_.trait_.element)
            .filter(|it| {
                if is_item(items.partial_eq(db), it) || is_item(items.partial_ord(db), it) {
                    let actual_bound_trait = ref_
                        .trait_
                        .element
                        .with_subst(db, std::slice::from_ref(&ref_.self_ty));
                    ctx.probe(|| {
                        ctx.combine_trait_refs(
                            ref_,
                            &TraitRef::new(ref_.self_ty.clone(), actual_bound_trait),
                        )
                    })
                } else {
                    true
                }
            })
            .map(|item| SelectionCandidate::ImplCandidate(ImplCandidate::DerivedTrait { item }));
        candidates.list.extend(derived);
    }

    // Mirrors rustc's `assemble_candidates_for_unsizing`
    // https://github.com/rust-lang/rust/blob/97d48bec2d/compiler/rustc_trait_selection/src/traits/select/candidate_assembly.rs#L741
    fn assemble_candidates_for_unsizing(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
    ) {
        let db = self.0.db;
        let source = &ref_.self_ty;
        let target = ref_.trait_.single_param_value(db);
        match (source.kind(), target.kind()) {
            // Trait+Kx+'a -> Trait+Ky+'b (upcasts)
            (TyKind::TraitObject(_), TyKind::TraitObject(_)) => {
                candidates
                    .list
                    .push(SelectionCandidate::BuiltinUnsizeCandidate);
            }
            // `T` -> `Trait`
            (_, TyKind::TraitObject(_)) => {
                candidates
                    .list
                    .push(SelectionCandidate::BuiltinUnsizeCandidate);
            }
            (TyKind::Infer(TyInfer::TyVar(_)), _) | (_, TyKind::Infer(TyInfer::TyVar(_))) => {
                candidates.ambiguous = true;
            }
            // `[T; n]` -> `[T]`
            (TyKind::Array(_), TyKind::Slice(_)) => {
                candidates
                    .list
                    .push(SelectionCandidate::BuiltinUnsizeCandidate);
            }
            // `Struct<T>` -> `Struct<U>`
            (TyKind::Adt(source), TyKind::Adt(target))
                if source.item == target.item
                    && matches!(
                        &source.item,
                        crate::types::ty::AnyRsStructOrEnumItemElement::StructItem(it)
                            if it.struct_kind(db) == RsStructKind::Struct
                    ) =>
            {
                candidates
                    .list
                    .push(SelectionCandidate::BuiltinUnsizeCandidate);
            }
            // `(.., T)` -> `(.., U)`
            (TyKind::Tuple(source), TyKind::Tuple(target))
                if source.types.len() == target.types.len() =>
            {
                candidates
                    .list
                    .push(SelectionCandidate::BuiltinUnsizeCandidate);
            }
            _ => {}
        }
    }

    fn assemble_candidates_from_auto_impls(
        &self,
        ref_: &TraitRef,
        candidates: &mut SelectionCandidateSet,
    ) {
        // For now, any type is considered to be `Sync + Send`
        // TODO implement auto trait logic
        candidates.list.push(SelectionCandidate::ParamCandidate {
            bound: BoundElement::new(ref_.trait_.element.clone()),
        });
    }
}

#[derive(Debug, Default)]
pub(super) struct SelectionCandidateSet {
    pub(super) list: Vec<SelectionCandidate>,
    pub(super) ambiguous: bool,
}

/// When does the builtin impl for `T: Trait` apply?
#[derive(Debug, Clone)]
pub(super) enum BuiltinImplConditions {
    /// The impl is conditional on `T1, T2, ...: Trait`.
    Where(Vec<Ty>),
    /// There is no built-in impl. There may be some other candidate (a where-clause or
    /// user-defined impl).
    None,
    /// It is unknown whether there is an impl.
    Ambiguous,
}
