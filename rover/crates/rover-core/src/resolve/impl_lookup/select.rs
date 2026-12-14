//! Trait selection: picking the candidate that satisfies an obligation.

use super::*;

impl<'db> ImplLookup<'db> {
    /// Checks that the trait can be selected on any deref level of the self type, e.g. for
    /// `&&T` for `&&T`, `&T` and `T`.
    pub fn can_select_with_deref(&self, ref_: &TraitRef, recursion_depth: usize) -> bool {
        self.coercion_sequence(ref_.self_ty.clone())
            .any(|it| self.can_select(&TraitRef::new(it, ref_.trait_.clone()), recursion_depth))
    }

    pub fn can_select(&self, ref_: &TraitRef, recursion_depth: usize) -> bool {
        self.select_strict_without_confirm(ref_, recursion_depth)
            .is_ok()
    }

    /// Same as [`ImplLookup::select`], but strictly evaluates all obligations (checks trait
    /// bounds) of impls.
    pub fn select_strict(
        &self,
        ref_: &TraitRef,
        recursion_depth: usize,
    ) -> SelectionResult<Selection> {
        self.select_strict_without_confirm(ref_, recursion_depth)
            .and_then(|candidate| self.confirm_candidate(ref_, &candidate, recursion_depth))
    }

    fn select_strict_without_confirm(
        &self,
        ref_: &TraitRef,
        recursion_depth: usize,
    ) -> SelectionResult<SelectionCandidate> {
        let result = self.select_without_confirm(ref_, BoundConstness::NotConst, recursion_depth);
        let SelectionResult::Ok(candidate) = &result else {
            return result;
        };
        // TODO optimize it. Obligations may be already evaluated, so we don't need to
        //  re-evaluate them
        if !self.can_evaluate_obligations(ref_, candidate, recursion_depth) {
            return SelectionResult::Err;
        }
        result
    }

    pub fn select(&self, ref_: &TraitRef, recursion_depth: usize) -> SelectionResult<Selection> {
        self.select_with_constness(ref_, BoundConstness::NotConst, recursion_depth)
    }

    /// If the trait ref is something like `T: Foo<U>`, selects an impl of the trait `Foo<U>`
    /// for the type `T`, i.e. `impl Foo<U> for T {}`.
    pub fn select_with_constness(
        &self,
        ref_: &TraitRef,
        constness: BoundConstness,
        recursion_depth: usize,
    ) -> SelectionResult<Selection> {
        self.select_without_confirm(ref_, constness, recursion_depth)
            .and_then(|candidate| self.confirm_candidate(ref_, &candidate, recursion_depth))
    }

    fn select_without_confirm(
        &self,
        ref_: &TraitRef,
        constness: BoundConstness,
        recursion_depth: usize,
    ) -> SelectionResult<SelectionCandidate> {
        if recursion_depth > DEFAULT_RECURSION_LIMIT {
            TypeInferenceMarks::TRAIT_SELECTION_OVERFLOW.hit();
            return SelectionResult::Err;
        }
        test_assert(|| !self.ctx().has_resolvable_type_vars(ref_));

        // BACKCOMPAT rustc 1.61.0: there are `~const Drop` bounds in stdlib that must be
        // always satisfied in a non-const context. In newer rustc versions these bounds are
        // removed
        if constness == BoundConstness::ConstIfConst
            && is_item(self.0.items.drop(self.0.db), &ref_.trait_.element)
        {
            return SelectionResult::Ok(SelectionCandidate::ParamCandidate {
                bound: BoundElement::new(ref_.trait_.element.clone()),
            });
        }

        let key = self.freshen(ref_);
        if let Some(cached) = self.0.trait_selection_cache.borrow().get(&key) {
            return cached.clone();
        }

        let data = &*self.0;
        let index = data.selection_stack.borrow().len();
        // The trait ref is entered once more before the cycle is cut, so that a cycle through
        // the normalization of a projection is reported by the projection cache
        let cycle_start = {
            let stack = data.selection_stack.borrow();
            let mut occurrences = stack
                .iter()
                .enumerate()
                .filter(|(_, it)| **it == key)
                .map(|(index, _)| index);
            occurrences.next().filter(|_| occurrences.next().is_some())
        };
        if let Some(head) = cycle_start {
            // An inductive cycle: the trait ref holds only if it can be proven without
            // assuming itself. A cycle through inference variables can't be decided yet
            let mut state = data.selection_state.get();
            state.cycle_head = Some(state.cycle_head.map_or(head, |it| it.min(head)));
            data.selection_state.set(state);
            return if ref_.needs_infer() {
                SelectionResult::Ambiguous(Vec::new())
            } else {
                SelectionResult::Err
            };
        }

        let mut state = if index == 0 {
            SelectionState::default()
        } else {
            data.selection_state.get()
        };
        state.steps += 1;
        state.exhausted |= state.steps > MAX_SELECTION_STEPS;
        data.selection_state.set(state);
        if state.exhausted {
            TypeInferenceMarks::TRAIT_SELECTION_OVERFLOW.hit();
            return SelectionResult::Err;
        }
        check_canceled_current();

        data.selection_stack.borrow_mut().push(key.clone());
        let guard = SelectionStackGuard(&data.selection_stack);
        let result = self.select_candidate(ref_, recursion_depth);
        drop(guard);

        let mut state = data.selection_state.get();
        let is_provisional = state.cycle_head.is_some_and(|head| head < index);
        if !is_provisional {
            state.cycle_head = None;
            data.selection_state.set(state);
        }
        // Once the budget is exhausted, only the outermost result is final
        if !is_provisional && (!state.exhausted || index == 0) {
            data.trait_selection_cache
                .borrow_mut()
                .insert(key, result.clone());
        }
        result
    }

    fn select_candidate(
        &self,
        ref_: &TraitRef,
        recursion_depth: usize,
    ) -> SelectionResult<SelectionCandidate> {
        match ref_.self_ty.kind() {
            TyKind::Infer(TyInfer::TyVar(_)) => return SelectionResult::Ambiguous(Vec::new()),
            // This condition is related to `TyFingerprint` internals: a fingerprint can't be
            // created for `TyInfer::TyVar`, and `TyReference` is a single special case: it is
            // unwrapped during the fingerprint creation
            TyKind::Reference(it)
                if matches!(it.referenced.kind(), TyKind::Infer(TyInfer::TyVar(_))) =>
            {
                return SelectionResult::Ambiguous(Vec::new());
            }
            _ => {}
        }

        let candidate_set = self.assemble_candidates(ref_, recursion_depth);

        if candidate_set.ambiguous {
            return SelectionResult::Ambiguous(Vec::new());
        }
        let mut candidates = candidate_set
            .list
            .into_iter()
            .filter(|it| {
                !matches!(
                    it,
                    SelectionCandidate::ImplCandidate(ImplCandidate::ExplicitImpl(
                        ImplCandidateExplicitImpl {
                            is_negative_impl: true,
                            ..
                        }
                    ))
                )
            })
            .collect::<Vec<_>>();

        match candidates.len() {
            0 => return SelectionResult::Err,
            1 => return SelectionResult::Ok(candidates.pop().expect("invariant: one candidate")),
            _ => {}
        }

        let mut filtered = candidates
            .into_iter()
            .filter(|it| self.can_evaluate_obligations(ref_, it, recursion_depth))
            .collect::<Vec<_>>();

        match filtered.len() {
            0 => return SelectionResult::Err,
            1 => return SelectionResult::Ok(filtered.pop().expect("invariant: one candidate")),
            _ => {}
        }

        let mut i = 0;
        while i < filtered.len() {
            let is_dup = (0..filtered.len()).filter(|&it| it != i).any(|it| {
                self.candidate_should_be_dropped_in_favor_of(
                    &ref_.self_ty,
                    &filtered[i],
                    &filtered[it],
                )
            });
            if is_dup {
                filtered.swap_remove(i);
            } else {
                i += 1;
                if i > 1 {
                    return SelectionResult::Ambiguous(filtered);
                }
            }
        }
        if filtered.len() == 1 {
            SelectionResult::Ok(filtered.pop().expect("invariant: one candidate"))
        } else {
            SelectionResult::Ambiguous(filtered)
        }
    }

    /// Replaces the inference variables by fresh ones numbered in order of appearance, so that
    /// independent cache lookups treat `S<A, B, A>` and `S<B, A, B>` as the same.
    pub(super) fn freshen<T: TypeFoldable>(&self, ty: &T) -> T {
        let mut ty_map: FxHashMap<TyInfer, Ty> = FxHashMap::default();
        let mut const_map: FxHashMap<CtInferVar, Const> = FxHashMap::default();
        let mut counter = 0u32;
        let mut next = || {
            let id = counter;
            counter += 1;
            id
        };
        let folded = ty.fold_ty_infer_with(|it| {
            ty_map
                .entry(it.clone())
                .or_insert_with(|| {
                    Ty::from(match it {
                        TyInfer::TyVar(_) => FreshTyInfer::TyVar(next()),
                        TyInfer::IntVar(_) => FreshTyInfer::IntVar(next()),
                        TyInfer::FloatVar(_) => FreshTyInfer::FloatVar(next()),
                    })
                })
                .clone()
        });
        folded.fold_ct_infer_with(|it| {
            const_map
                .entry(it.clone())
                .or_insert_with(|| Const::from(FreshCtInferVar { id: next() }))
                .clone()
        })
    }

    fn can_evaluate_obligations(
        &self,
        ref_: &TraitRef,
        candidate: &SelectionCandidate,
        recursion_depth: usize,
    ) -> bool {
        let ctx = self.ctx();
        ctx.probe(|| {
            let Some(selection) = self
                .confirm_candidate(ref_, candidate, recursion_depth)
                .ok()
            else {
                return false;
            };
            let fulfill = FulfillmentContext::new(false);
            fulfill.register_predicate_obligations(ctx, selection.nested_obligations);
            fulfill.select_until_error(ctx, self)
        })
    }

    // https://github.com/rust-lang/rust/blob/3a90bedb332d/compiler/rustc_trait_selection/src/traits/select/mod.rs#L1522
    fn candidate_should_be_dropped_in_favor_of(
        &self,
        self_ty: &Ty,
        victim: &SelectionCandidate,
        other: &SelectionCandidate,
    ) -> bool {
        use SelectionCandidate::*;

        if victim.is_equivalent_to(other) {
            return true;
        }
        let is_builtin_without_nested = |it: &SelectionCandidate| {
            matches!(
                it,
                BuiltinCandidate { has_nested: false } | ConstDestructCandidate
            )
        };
        // ClosureCandidate, GeneratorCandidate, BuiltinObjectCandidate and TraitAliasCandidate
        // are not supported; trait upcasting is a BuiltinUnsizeCandidate
        let is_non_param = |it: &SelectionCandidate| {
            matches!(
                it,
                ImplCandidate(_)
                    | FnPointerCandidate
                    | BuiltinUnsizeCandidate
                    | BuiltinCandidate { .. }
                    | ObjectCandidate
                    | ProjectionCandidate { .. }
            )
        };
        let is_impl_like = |it: &SelectionCandidate| {
            matches!(
                it,
                ImplCandidate(_)
                    | FnPointerCandidate
                    | BuiltinUnsizeCandidate
                    | BuiltinCandidate { .. }
            )
        };
        let is_object_or_projection =
            |it: &SelectionCandidate| matches!(it, ObjectCandidate | ProjectionCandidate { .. });

        if is_builtin_without_nested(other) {
            return true;
        }
        if is_builtin_without_nested(victim) {
            return false;
        }
        if let ParamCandidate { bound } = other
            && is_non_param(victim)
        {
            return TypeInferenceMarks::WINNOW_PARAM_CANDIDATE_WINS
                .hit_on_true(!(self_ty.is_global() && bound.is_global()));
        }
        if let ParamCandidate { bound } = victim
            && is_non_param(other)
        {
            return TypeInferenceMarks::WINNOW_PARAM_CANDIDATE_LOSES
                .hit_on_true(self_ty.is_global() && bound.is_global());
        }
        if is_object_or_projection(other) && is_impl_like(victim) {
            return TypeInferenceMarks::WINNOW_OBJECT_OR_PROJECTION_CANDIDATE_WINS
                .hit_on_true(true);
        }
        if is_impl_like(other) && is_object_or_projection(victim) {
            return false;
        }
        // Basic specialization
        if let (
            ImplCandidate(self::ImplCandidate::ExplicitImpl(victim)),
            ImplCandidate(self::ImplCandidate::ExplicitImpl(other)),
        ) = (victim, other)
            && matches!(victim.formal_self_ty.kind(), TyKind::TypeParameter(_))
            && !matches!(other.formal_self_ty.kind(), TyKind::TypeParameter(_))
            && self.impl_specializes(other, victim)
        {
            TypeInferenceMarks::WINNOW_SPECIALIZATION.hit();
            return true;
        }
        false
    }

    /// Whether the header of the impl `specific` is an instance of the header of `general`:
    /// `impl Tr<u8> for S` specializes `impl<T> Tr<u8> for T`, while `impl Tr<str> for S` does
    /// not specialize `impl<T: ?Sized> Tr<T> for T` (both only match `S: Tr<?U>` while `?U` is
    /// unknown, which is ambiguous). `impl TryFrom<u32> for char` does not specialize
    /// `impl<T, U: Into<T>> TryFrom<U> for T` either, because `u32: Into<char>` doesn't hold.
    fn impl_specializes(
        &self,
        specific: &ImplCandidateExplicitImpl,
        general: &ImplCandidateExplicitImpl,
    ) -> bool {
        let db = self.0.db;
        let general_impl = RsCachedImplItem::for_impl(db, &general.impl_);
        let Some((_, generics, const_generics)) = general_impl.type_and_generics(db) else {
            return true;
        };
        let specific_trait_ref = TraitRef::new(
            specific.formal_self_ty.clone(),
            specific
                .formal_trait
                .substitute(&self_subst(specific.formal_self_ty.clone())),
        );
        let ctx = self.ctx();
        ctx.probe(|| {
            let (subst, general_trait_ref, _) = prepare_subst_and_trait_ref_raw(
                ctx,
                self,
                generics,
                const_generics,
                &general.formal_self_ty,
                &general.formal_trait,
                0,
            );
            if !ctx.combine_trait_refs(&general_trait_ref, &specific_trait_ref) {
                return false;
            }
            // Only the bounds that are fully known for the specific header are checked: bounds
            // on its own type parameters would need its parameter environment
            let general_subst = &ctx.resolve_type_vars_if_possible(&subst)
                + &self_subst(specific.formal_self_ty.clone());
            let general_decl = AnyRsGenericDeclaration::from(general.impl_.clone());
            let known_bounds = ctx
                .instantiate_bounds(self, &general_decl.predicates(db), &general_subst, 0)
                .into_iter()
                .map(|it| ctx.resolve_type_vars_if_possible(&it))
                .filter(|it| !it.needs_infer() && !it.needs_subst())
                .collect::<Vec<_>>();
            if known_bounds.is_empty() {
                return true;
            }
            let fulfill = FulfillmentContext::new(false);
            fulfill.register_predicate_obligations(ctx, known_bounds);
            fulfill.select_until_error(ctx, self)
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SelectionResult<T> {
    Err,
    Ambiguous(Vec<SelectionCandidate>),
    Ok(T),
}

impl<T> SelectionResult<T> {
    pub fn ok(self) -> Option<T> {
        match self {
            SelectionResult::Ok(result) => Some(result),
            SelectionResult::Err | SelectionResult::Ambiguous(_) => None,
        }
    }

    pub fn is_ok(&self) -> bool {
        matches!(self, SelectionResult::Ok(_))
    }

    pub fn map<R>(self, action: impl FnOnce(T) -> R) -> SelectionResult<R> {
        match self {
            SelectionResult::Err => SelectionResult::Err,
            SelectionResult::Ambiguous(candidates) => SelectionResult::Ambiguous(candidates),
            SelectionResult::Ok(result) => SelectionResult::Ok(action(result)),
        }
    }

    pub fn and_then<R>(self, action: impl FnOnce(T) -> SelectionResult<R>) -> SelectionResult<R> {
        match self {
            SelectionResult::Err => SelectionResult::Err,
            SelectionResult::Ambiguous(candidates) => SelectionResult::Ambiguous(candidates),
            SelectionResult::Ok(result) => action(result),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Selection {
    pub impl_: AnyRsTraitOrImpl,
    pub nested_obligations: Vec<Obligation>,
    pub subst: Substitution,
}

impl Selection {
    pub fn new(
        impl_: AnyRsTraitOrImpl,
        nested_obligations: Vec<Obligation>,
        subst: Substitution,
    ) -> Selection {
        Selection {
            impl_,
            nested_obligations,
            subst,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[allow(clippy::enum_variant_names)]
pub enum SelectionCandidate {
    BuiltinCandidate {
        /// `false` if there are no *further* obligations.
        has_nested: bool,
    },
    ParamCandidate {
        bound: BoundElement<PsiNode<RsTraitItem>>,
    },
    ImplCandidate(ImplCandidate),
    ProjectionCandidate {
        bound: BoundElement<PsiNode<RsTraitItem>>,
    },
    /// See `ImplLookup::get_ty_function_impls`.
    FnPointerCandidate,
    ObjectCandidate,
    BuiltinUnsizeCandidate,
    ConstDestructCandidate,
}

impl SelectionCandidate {
    /// See [`Ty::is_equivalent_to`].
    pub fn is_equivalent_to(&self, other: &SelectionCandidate) -> bool {
        match (self, other) {
            (
                SelectionCandidate::ParamCandidate { bound },
                SelectionCandidate::ParamCandidate { bound: other },
            )
            | (
                SelectionCandidate::ProjectionCandidate { bound },
                SelectionCandidate::ProjectionCandidate { bound: other },
            ) => bound.is_equivalent_to(other),
            (SelectionCandidate::ParamCandidate { .. }, _)
            | (SelectionCandidate::ProjectionCandidate { .. }, _) => false,
            (
                SelectionCandidate::ImplCandidate(ImplCandidate::ExplicitImpl(it)),
                SelectionCandidate::ImplCandidate(ImplCandidate::ExplicitImpl(other)),
            ) => it.impl_ == other.impl_,
            (SelectionCandidate::ImplCandidate(ImplCandidate::ExplicitImpl(_)), _) => false,
            _ => self == other,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ImplCandidate {
    ExplicitImpl(ImplCandidateExplicitImpl),
    DerivedTrait { item: PsiNode<RsTraitItem> },
}

/// A candidate impl:
///
/// ```text
/// impl<A, B> Foo<A> for Bar<B> {}
/// |   |      |          |
/// |   |      |          formal_self_ty
/// |   |      formal_trait
/// |   subst
/// impl_
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImplCandidateExplicitImpl {
    pub impl_: PsiNode<RsImplItem>,
    pub formal_self_ty: Ty,
    pub formal_trait: BoundElement<PsiNode<RsTraitItem>>,
    /// `true` for a negative impl: `impl !Sync for Foo {}`.
    pub is_negative_impl: bool,
}

impl ImplCandidateExplicitImpl {
    /// Associated types are normalized with the lookup relative to the impl; inside trait
    /// selection the lookup owning `ctx` is used instead.
    pub fn prepare_subst_and_trait_ref(
        &self,
        db: &RoverDb,
        ctx: &RsInferenceContext<'_>,
        recursion_depth: usize,
    ) -> (Substitution, TraitRef, Vec<Obligation>) {
        let lookup = ImplLookup::relative_to(ctx.db, &self.impl_);
        self.prepare_subst_and_trait_ref_with_lookup(db, ctx, &lookup, recursion_depth)
    }

    pub(super) fn prepare_subst_and_trait_ref_with_lookup<'db>(
        &self,
        db: &RoverDb,
        ctx: &RsInferenceContext<'db>,
        lookup: &ImplLookup<'db>,
        recursion_depth: usize,
    ) -> (Substitution, TraitRef, Vec<Obligation>) {
        let impl_ = AnyRsGenericDeclaration::from(self.impl_.clone());
        prepare_subst_and_trait_ref_raw(
            ctx,
            lookup,
            &impl_.generics(db),
            &impl_.const_generics(db),
            &self.formal_self_ty,
            &self.formal_trait,
            recursion_depth,
        )
    }
}

pub(super) fn prepare_subst_and_trait_ref_raw<'db>(
    ctx: &RsInferenceContext<'db>,
    lookup: &ImplLookup<'db>,
    type_generics: &[TyTypeParameter],
    const_generics: &[CtConstParameter],
    formal_self_ty: &Ty,
    formal_trait: &BoundElement<PsiNode<RsTraitItem>>,
    recursion_depth: usize,
) -> (Substitution, TraitRef, Vec<Obligation>) {
    let subst = Substitution::new(
        type_generics
            .iter()
            .map(|it| (it.clone(), ctx.type_var_for_param(it.clone())))
            .collect(),
        FxIndexMap::default(),
        const_generics
            .iter()
            .map(|it| (it.clone(), ctx.const_var_for_param(it.clone())))
            .collect(),
    );
    let subst_self_ty = formal_self_ty.substitute(&subst);
    let bound_subst = formal_trait
        .substitute(&subst)
        .substitute(&self_subst(subst_self_ty.clone()))
        .subst;
    let raw_impl_trait_ref = TraitRef::new(
        subst_self_ty,
        BoundElement::with_subst(formal_trait.element.clone(), bound_subst),
    );
    let normalized =
        ctx.normalize_associated_types_in(lookup, &raw_impl_trait_ref, recursion_depth);
    (subst, normalized.value, normalized.obligations)
}
