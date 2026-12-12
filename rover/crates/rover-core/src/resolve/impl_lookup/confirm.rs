//! Confirmation of selected candidates into nested obligations.

use super::*;

impl<'db> ImplLookup<'db> {
    // https://github.com/rust-lang/rust/blob/3a90bedb332d/compiler/rustc_trait_selection/src/traits/select/confirmation.rs#L40
    pub(super) fn confirm_candidate(
        &self,
        ref_: &TraitRef,
        candidate: &SelectionCandidate,
        recursion_depth: usize,
    ) -> SelectionResult<Selection> {
        match candidate {
            SelectionCandidate::BuiltinCandidate { has_nested } => SelectionResult::Ok(
                self.confirm_builtin_candidate(ref_, recursion_depth, *has_nested),
            ),
            SelectionCandidate::ParamCandidate { bound } => {
                SelectionResult::Ok(self.confirm_param_candidate(ref_, bound))
            }
            SelectionCandidate::ImplCandidate(candidate) => {
                SelectionResult::Ok(self.confirm_impl_candidate(ref_, candidate, recursion_depth))
            }
            SelectionCandidate::ProjectionCandidate { bound } => {
                SelectionResult::Ok(self.confirm_projection_candidate(ref_, bound))
            }
            SelectionCandidate::ObjectCandidate => {
                SelectionResult::Ok(self.confirm_object_candidate(ref_))
            }
            SelectionCandidate::BuiltinUnsizeCandidate => {
                self.confirm_builtin_unsize_candidate(ref_, recursion_depth)
            }
            SelectionCandidate::FnPointerCandidate => {
                SelectionResult::Ok(self.confirm_fn_pointer_candidate(ref_))
            }
            SelectionCandidate::ConstDestructCandidate => SelectionResult::Ok(Selection::new(
                ref_.trait_.element.clone().into(),
                Vec::new(),
                Substitution::empty(),
            )),
        }
    }

    fn confirm_builtin_candidate(
        &self,
        ref_: &TraitRef,
        recursion_depth: usize,
        has_nested: bool,
    ) -> Selection {
        let db = self.0.db;
        let items = &self.0.items;
        let trait_ = &ref_.trait_.element;
        let obligations = if has_nested {
            let conditions = if is_item(items.copy(db), trait_) || is_item(items.clone(db), trait_)
            {
                self.copy_clone_conditions(&ref_.self_ty)
            } else if is_item(items.sized(db), trait_) {
                self.sized_conditions(ref_)
            } else {
                tracing::error!("unexpected builtin trait {trait_:?}");
                BuiltinImplConditions::None
            };
            match conditions {
                BuiltinImplConditions::Where(nested) => {
                    self.collect_predicates_for_types(recursion_depth + 1, trait_, &nested)
                }
                _ => {
                    tracing::error!(
                        "obligation {ref_:?} had matched a builtin impl but now doesn't"
                    );
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        };
        Selection::new(trait_.clone().into(), obligations, Substitution::empty())
    }

    fn collect_predicates_for_types(
        &self,
        recursion_depth: usize,
        trait_: &PsiNode<RsTraitItem>,
        types: &[Ty],
    ) -> Vec<Obligation> {
        let db = self.0.db;
        let ctx = self.ctx();
        types
            .iter()
            .flat_map(|it| {
                let normalized = ctx.normalize_associated_types_in(self, it, recursion_depth);
                let mut obligations = normalized.obligations;
                obligations.push(Obligation::new(
                    recursion_depth,
                    Predicate::trait_(TraitRef::new(normalized.value, trait_.with_subst(db, &[]))),
                ));
                obligations
            })
            .collect()
    }

    fn confirm_param_candidate(
        &self,
        ref_: &TraitRef,
        bound: &BoundElement<PsiNode<RsTraitItem>>,
    ) -> Selection {
        test_assert(|| !bound.contains_ty_of_class(|it| matches!(it.kind(), TyKind::Infer(_))));
        self.ctx().combine_bound_elements(bound, &ref_.trait_);
        Selection::new(
            bound.element.clone().into(),
            Vec::new(),
            Substitution::empty(),
        )
    }

    fn confirm_impl_candidate(
        &self,
        ref_: &TraitRef,
        candidate: &ImplCandidate,
        recursion_depth: usize,
    ) -> Selection {
        let candidate = match candidate {
            ImplCandidate::DerivedTrait { item } => {
                return self.confirm_derived_candidate(ref_, item, recursion_depth);
            }
            ImplCandidate::ExplicitImpl(candidate) => candidate,
        };
        let db = self.0.db;
        let ctx = self.ctx();
        let is_infer = |it: &Ty| matches!(it.kind(), TyKind::Infer(_));
        test_assert(|| !candidate.formal_self_ty.contains_ty_of_class(is_infer));
        test_assert(|| !candidate.formal_trait.contains_ty_of_class(is_infer));
        let (subst, prepared_ref, type_obligations) =
            candidate.prepare_subst_and_trait_ref_with_lookup(db, ctx, self, recursion_depth + 1);
        ctx.combine_trait_refs(ref_, &prepared_ref);
        // Type vars are pre-resolved to simplify caching of already inferred obligations on
        // fulfillment
        let candidate_subst =
            &ctx.resolve_type_vars_if_possible(&subst) + &self_subst(ref_.self_ty.clone());
        let impl_ = AnyRsGenericDeclaration::from(candidate.impl_.clone());
        let mut obligations = type_obligations;
        obligations.extend(ctx.instantiate_bounds(
            self,
            &impl_.predicates(db),
            &candidate_subst,
            recursion_depth + 1,
        ));
        Selection::new(candidate.impl_.clone().into(), obligations, candidate_subst)
    }

    fn confirm_derived_candidate(
        &self,
        ref_: &TraitRef,
        item: &PsiNode<RsTraitItem>,
        recursion_depth: usize,
    ) -> Selection {
        let db = self.0.db;
        let items = &self.0.items;
        // `TyAdt` is guaranteed by `assemble_candidates`
        let TyKind::Adt(self_ty) = ref_.self_ty.kind() else {
            tracing::error!("derived candidate for a non-ADT type {:?}", ref_.self_ty);
            return Selection::new(item.clone().into(), Vec::new(), Substitution::empty());
        };
        // For `#[derive(Clone)] struct S<T>(T);` the obligation `T: Clone` is added
        let obligations = self_ty
            .type_arguments
            .iter()
            .map(|it| {
                Obligation::new(
                    recursion_depth + 1,
                    Predicate::trait_(TraitRef::new(it.clone(), BoundElement::new(item.clone()))),
                )
            })
            .collect();
        let trait_ = &ref_.trait_.element;
        if is_item(items.partial_eq(db), trait_) || is_item(items.partial_ord(db), trait_) {
            let actual_bound_trait = trait_.with_subst(db, std::slice::from_ref(&ref_.self_ty));
            self.ctx().combine_trait_refs(
                ref_,
                &TraitRef::new(ref_.self_ty.clone(), actual_bound_trait),
            );
        }
        Selection::new(item.clone().into(), obligations, Substitution::empty())
    }

    fn confirm_projection_candidate(
        &self,
        ref_: &TraitRef,
        bound: &BoundElement<PsiNode<RsTraitItem>>,
    ) -> Selection {
        if let TyKind::Projection(projection) = ref_.self_ty.kind() {
            let subst = projection_subst(projection);
            self.ctx().combine_trait_refs(
                ref_,
                &TraitRef::new(ref_.self_ty.clone(), bound.substitute(&subst)),
            );
        } else {
            tracing::error!(
                "projection candidate for a non-projection type {:?}",
                ref_.self_ty
            );
        }
        Selection::new(
            ref_.trait_.element.clone().into(),
            Vec::new(),
            Substitution::empty(),
        )
    }

    fn confirm_object_candidate(&self, ref_: &TraitRef) -> Selection {
        let db = self.0.db;
        let traits = match ref_.self_ty.kind() {
            TyKind::TraitObject(it) => it.get_trait_bounds_transitively(db),
            TyKind::Anon(it) => it.get_trait_bounds_transitively(db),
            _ => Vec::new(),
        };
        // Already checked in `assemble_candidates_from_object_ty`
        let Some(be) = traits
            .into_iter()
            .find(|it| it.element == ref_.trait_.element)
        else {
            tracing::error!("corrupted trait selection of {ref_:?}");
            return Selection::new(
                ref_.trait_.element.clone().into(),
                Vec::new(),
                Substitution::empty(),
            );
        };
        self.ctx().combine_bound_elements(&be, &ref_.trait_);
        Selection::new(be.element.into(), Vec::new(), Substitution::empty())
    }

    // Mirrors rustc's `confirm_builtin_unsize_candidate`
    // https://github.com/rust-lang/rust/blob/97d48bec2d/compiler/rustc_trait_selection/src/traits/select/confirmation.rs#L865
    fn confirm_builtin_unsize_candidate(
        &self,
        ref_: &TraitRef,
        recursion_depth: usize,
    ) -> SelectionResult<Selection> {
        let db = self.0.db;
        let ctx = self.ctx();
        let unsize_trait = &ref_.trait_.element;
        let Some(unsize_type_param) = type_param_single(db, unsize_trait) else {
            return SelectionResult::Err;
        };
        let source = ctx.shallow_resolve(&ref_.self_ty);
        let Some(target) = ref_.trait_.subst.get_ty_type_parameter(&unsize_type_param) else {
            return SelectionResult::Err;
        };
        let target = ctx.shallow_resolve(target);
        let ok_selection = |nested_obligations: Vec<Obligation>| {
            Selection::new(
                unsize_trait.clone().into(),
                nested_obligations,
                [(unsize_type_param.clone(), target.clone())]
                    .into_iter()
                    .collect::<FxIndexMap<_, _>>()
                    .to_type_subst(),
            )
        };
        let unsize_obligation = |source: Ty, target: Ty| {
            Obligation::new(
                recursion_depth + 1,
                Predicate::trait_(TraitRef::new(
                    source,
                    unsize_trait.with_subst(db, std::slice::from_ref(&target)),
                )),
            )
        };
        match (source.kind(), target.kind()) {
            // `Trait+Kx+'a` -> `SuperTrait+Ky+'b` (upcasts)
            (TyKind::TraitObject(source_object), TyKind::TraitObject(target_object)) => {
                if self.can_upcast_trait_object(source_object, target_object) {
                    TypeInferenceMarks::UNSIZE_TO_TRAIT_OBJECT.hit();
                    return SelectionResult::Ok(ok_selection(Vec::new()));
                }
            }
            // `T` -> `Trait`
            (_, TyKind::TraitObject(_)) => {
                // TODO implement unsizing. Currently always allowed
                TypeInferenceMarks::UNSIZE_TO_TRAIT_OBJECT.hit();
                return SelectionResult::Ok(ok_selection(Vec::new()));
            }
            // `[T; n]` -> `[T]`
            (TyKind::Array(source), TyKind::Slice(target_slice)) => {
                if ctx
                    .combine_types(&target_slice.element_type, &source.base)
                    .is_ok()
                {
                    TypeInferenceMarks::UNSIZE_ARRAY_TO_SLICE.hit();
                    return SelectionResult::Ok(ok_selection(Vec::new()));
                }
            }
            // `Struct<T>` -> `Struct<U>`
            (TyKind::Adt(source_adt), TyKind::Adt(target_adt)) => {
                // Guaranteed by `assemble_candidates`
                let crate::types::ty::AnyRsStructOrEnumItemElement::StructItem(struct_) =
                    &source_adt.item
                else {
                    return SelectionResult::Err;
                };
                if source_adt.item != target_adt.item {
                    return SelectionResult::Err;
                }
                let fields = struct_.fields(db);
                let Some(last_field) = fields.last() else {
                    return SelectionResult::Err;
                };
                let Some(last_field_type) = last_field.type_reference(db).map(|it| it.raw_type(db))
                else {
                    return SelectionResult::Err;
                };
                let mut unsizing_params = FxHashSet::default();
                // TODO consider const params
                last_field_type.visit_type_parameters(|ty| {
                    unsizing_params.insert(ty.clone());
                    false
                });
                for field in &fields {
                    if field == last_field {
                        break;
                    }
                    let Some(field_type) = field.type_reference(db).map(|it| it.raw_type(db))
                    else {
                        continue;
                    };
                    field_type.visit_type_parameters(|ty| {
                        unsizing_params.remove(ty);
                        false
                    });
                }
                if unsizing_params.is_empty() {
                    return SelectionResult::Err;
                }

                let source_subst = source_adt.type_parameter_values(db);
                let target_subst = target_adt.type_parameter_values(db);

                // Check that the source struct with the target's unsizing parameters is equal
                // to the target.
                let subst = source_subst.map_type_values(|key, value| {
                    if unsizing_params.contains(key) {
                        target_subst
                            .get_ty_type_parameter(key)
                            .cloned()
                            .unwrap_or_else(Ty::unknown)
                    } else {
                        value.clone()
                    }
                });
                let new_struct = source_adt.item.declared_type(db).substitute(&subst);
                if ctx.combine_types(&target, &new_struct).is_err() {
                    return SelectionResult::Err;
                }

                // Extract `TailField<T>` and `TailField<U>` from `Struct<T>` and `Struct<U>`.
                let source_tail = last_field_type.substitute(&source_subst);
                let target_tail = last_field_type.substitute(&target_subst);

                // Construct the nested `TailField<T>: Unsize<TailField<U>>` predicate.
                let nested = unsize_obligation(source_tail, target_tail);
                TypeInferenceMarks::UNSIZE_STRUCT.hit();
                return SelectionResult::Ok(ok_selection(vec![nested]));
            }
            // `(.., T)` -> `(.., U)`
            (TyKind::Tuple(source_tuple), TyKind::Tuple(target_tuple)) => {
                let (Some(source_last), Some(target_last)) =
                    (source_tuple.types.last(), target_tuple.types.last())
                else {
                    return SelectionResult::Err;
                };
                // Check that the source tuple with the target's last element is equal to the
                // target
                let mut new_types = source_tuple.types[..source_tuple.types.len() - 1].to_vec();
                new_types.push(target_last.clone());
                let new_tuple = Ty::from(TyTuple::new(new_types));
                if ctx.combine_types(&target, &new_tuple).is_err() {
                    return SelectionResult::Err;
                }
                // Construct the nested `T: Unsize<U>` predicate.
                let nested = unsize_obligation(source_last.clone(), target_last.clone());
                TypeInferenceMarks::UNSIZE_TUPLE.hit();
                return SelectionResult::Ok(ok_selection(vec![nested]));
            }
            _ => {}
        }
        SelectionResult::Err
    }

    /// Every bound of `target` (the principal trait and the auto traits) must be a transitive
    /// supertrait of a bound of `source` with the same generic arguments and associated types.
    fn can_upcast_trait_object(&self, source: &TyTraitObject, target: &TyTraitObject) -> bool {
        if source.has_unresolved_bound || target.has_unresolved_bound {
            return true;
        }
        let ctx = self.ctx();
        let source_bounds = source.get_trait_bounds_transitively(self.0.db);
        ctx.commit_if_not_null(|| {
            target
                .traits
                .iter()
                .all(|target_bound| {
                    source_bounds
                        .iter()
                        .filter(|it| it.element == target_bound.element)
                        .any(|source_bound| {
                            ctx.commit_if_not_null(|| {
                                ctx.combine_bound_elements(source_bound, target_bound)
                                    .then_some(())
                            })
                            .is_some()
                        })
                })
                .then_some(())
        })
        .is_some()
    }

    fn confirm_fn_pointer_candidate(&self, ref_: &TraitRef) -> Selection {
        let self_subst = self_subst(ref_.self_ty.clone());
        let Some(impl_) = self
            .get_ty_function_impls(&ref_.self_ty)
            .into_iter()
            .find(|be| self.is_matching_fn_impl(be, ref_))
        else {
            tracing::error!("no function impl matches {ref_:?}");
            return Selection::new(ref_.trait_.element.clone().into(), Vec::new(), self_subst);
        };
        self.ctx().combine_bound_elements(&impl_, &ref_.trait_);
        Selection::new(impl_.element.into(), Vec::new(), self_subst)
    }
}
