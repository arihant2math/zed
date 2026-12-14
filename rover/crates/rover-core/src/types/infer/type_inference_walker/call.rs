//! Inference of calls, method calls and field accesses.

use super::*;

impl<'a, 'db> RsTypeInferenceWalker<'a, 'db> {
    pub(super) fn infer_call_expr_type(
        &mut self,
        expr: &PsiNode<RsCallExpr>,
        expected: Expectation,
    ) -> Ty {
        let db = self.db();
        let lookup = self.lookup;
        let callee_expr = expr.expr(db);
        let base_ty = match &callee_expr {
            Some(callee_expr) => {
                let ty = self.infer_type(callee_expr);
                self.resolve_type_vars_with_obligations(&ty)
            }
            None => Ty::unknown(),
        };
        let mut coercion_sequence = lookup.coercion_sequence(base_ty.clone());
        let mut deref_ty = None;
        for ty in coercion_sequence.by_ref() {
            if let Some(it) = lookup.as_ty_function(&ty) {
                deref_ty = Some(it);
            }
        }
        self.ctx
            .fulfill
            .register_predicate_obligations(self.ctx, coercion_sequence.obligations());
        if let Some(callee_expr) = &callee_expr {
            self.ctx.apply_adjustments(
                &any_element(callee_expr),
                coercion_sequence.steps().to_adjustments(db, self.items()),
            );
        }

        if !base_ty.is_unknown() && deref_ty.is_none() {
            self.ctx
                .add_diagnostic(RsDiagnostic::expected_function(db, expr.clone()));
        }
        let (arguments, disabled_arguments) =
            partition_arguments_by_cfg(db, expr.syntax_node(db).value_argument_list().as_ref());
        let callee_ty = match deref_ty {
            Some(it) => self.register(it),
            None => Ty::from(Self::unknown_ty_function(arguments.len())),
        };
        let callee_ty = self
            .ctx
            .resolve_type_vars_if_possible(&self.normalize_associated_types_deeply(&callee_ty));
        let fn_sig = fn_sig_of(&callee_ty)
            .cloned()
            .unwrap_or_else(|| Self::unknown_ty_function(arguments.len()).fn_sig);
        let expected_input_tys = self.expected_inputs_for_expected_output(
            &expected,
            &fn_sig.ret_type,
            &fn_sig.param_types,
        );
        self.infer_cfg_argument_types(
            &fn_sig.param_types,
            &expected_input_tys,
            &arguments,
            &disabled_arguments,
        );
        fn_sig.ret_type
    }

    /// Unifies the output type with the expected type early, for more coercions and forward
    /// type information on the input expressions.
    fn expected_inputs_for_expected_output(
        &self,
        expected_ret: &Expectation,
        formal_ret: &Ty,
        formal_args: &[Ty],
    ) -> Vec<Ty> {
        let formal_ret = self.resolve_type_vars_with_obligations(formal_ret);
        let Some(ret_ty) = expected_ret.only_has_ty(self.ctx) else {
            return Vec::new();
        };
        // Rustc does `fudge` instead of `probe` here. But `fudge` seems useless in our
        // simplified type inference because we don't produce new type variables during
        // unification
        // https://github.com/rust-lang/rust/blob/50cf76c24bf6f266ca6d253a/compiler/rustc_infer/src/infer/fudge.rs#L98
        self.ctx.probe(|| {
            if self.ctx.combine_types(&ret_ty, &formal_ret).is_ok() {
                formal_args
                    .iter()
                    .map(|it| self.ctx.resolve_type_vars_if_possible(it))
                    .collect()
            } else {
                Vec::new()
            }
        })
    }

    fn infer_method_call_expr_type(
        &mut self,
        receiver: Ty,
        method_call: &PsiNode<RsMethodCall>,
        expected: Expectation,
    ) -> Ty {
        let db = self.db();
        let (arguments, disabled_arguments) = partition_arguments_by_cfg(
            db,
            method_call.syntax_node(db).value_argument_list().as_ref(),
        );
        let callee = {
            let variants = resolve_method_call_reference_with_receiver_type(
                db,
                self.lookup,
                &receiver,
                method_call,
            );
            let callee = self.pick_single_method(&receiver, variants.clone(), method_call);
            // If we failed to resolve ambiguity just write the all possible methods
            let variants_for_display = match &callee {
                Some(callee) => vec![callee.to_method_resolve_variant(db)],
                None => variants.clone(),
            };
            self.ctx
                .write_resolved_method(method_call, variants_for_display);

            callee.or_else(|| variants.first().map(MethodPick::from))
        };
        let Some(callee) = callee else {
            let method_type = Self::unknown_ty_function(arguments.len());
            let param_types = method_type.fn_sig.param_types;
            self.infer_cfg_argument_types(
                &param_types,
                &param_types,
                &arguments,
                &disabled_arguments,
            );
            return method_type.fn_sig.ret_type;
        };

        self.ctx
            .fulfill
            .register_predicate_obligations(self.ctx, callee.obligations.clone());

        let mut adjustments = callee.deref_steps.to_adjustments(db, self.items());
        let last_deref_ty = adjustments
            .last()
            .map(|it| it.target.clone())
            .unwrap_or_else(|| receiver.clone());
        if let Some(AutorefOrPtrAdjustment::Autoref { mutability, unsize }) =
            callee.autoref_or_ptr_adjustment
        {
            adjustments.push(Adjustment::borrow_reference(TyReference::new(
                last_deref_ty.clone(),
                mutability,
            )));
            if unsize {
                match last_deref_ty.kind() {
                    TyKind::Array(array) => {
                        let unsized_ty = Ty::from(TySlice::new(array.base.clone()));
                        adjustments.push(Adjustment::unsize(Ty::from(TyReference::new(
                            unsized_ty, mutability,
                        ))));
                    }
                    _ => tracing::error!(
                        "AutorefOrPtrAdjustment's unsize flag should only be set for array ty, \
                         found `{last_deref_ty:?}`"
                    ),
                }
            }
        }
        self.ctx
            .apply_adjustments(&any_element(&method_call.receiver(db)), adjustments);

        let callee_declaration = AnyRsGenericDeclaration::from(callee.element.clone());
        let const_arguments = method_call.const_arguments(db);
        self.infer_const_argument_types(&callee_declaration.const_parameters(db), &const_arguments);

        let new_subst = self.ctx.instantiate_method_owner_substitution_method_pick(
            self.lookup,
            &callee,
            Some(method_call),
        );
        let new_subst = self.ctx.instantiate_bounds_rs_generic_declaration(
            self.lookup,
            &callee_declaration,
            Some(callee.formal_self_ty.clone()),
            &new_subst,
        );

        let type_subst: FxIndexMap<TyTypeParameter, Ty> = callee_declaration
            .type_parameters(db)
            .iter()
            .map(|it| TyTypeParameter::named(db, it))
            .zip(
                method_call
                    .type_arguments(db)
                    .iter()
                    .map(|it| it.raw_type(db)),
            )
            .collect();

        let resolver = PathExprResolver::from_context(self.ctx);
        let const_subst = callee_declaration
            .const_parameters(db)
            .iter()
            .zip(&const_arguments)
            .map(|(parameter, psi_value)| {
                let expected_ty = parameter
                    .type_reference(db)
                    .map(|it| self.normalize_associated_types_in(&it.raw_type(db)))
                    .unwrap_or_else(Ty::unknown);
                let value = psi_value.to_const(db, &expected_ty, Some(&resolver));
                (CtConstParameter::new(db, parameter), value)
            })
            .collect();

        let fn_subst = Substitution::new(type_subst, FxIndexMap::default(), const_subst);
        self.unify_subst(&fn_subst, &new_subst);

        let method_type = self.normalize_associated_types_deeply(
            &Ty::from(TypeInferenceWalkerRsFunctionExt::type_(&callee.element, db))
                .substitute(&new_subst),
        );
        let fn_sig = fn_sig_of(&method_type)
            .cloned()
            .unwrap_or_else(|| Self::unknown_ty_function(arguments.len() + 1).fn_sig);
        // Drop the first parameter type because it's the type of `self`, and it doesn't have a
        // value in the argument list.
        let formal_input_tys = fn_sig.param_types.get(1..).unwrap_or_default();
        let expected_input_tys = if !callee.element.is_async(db) {
            self.expected_inputs_for_expected_output(&expected, &fn_sig.ret_type, formal_input_tys)
        } else {
            Vec::new()
        };
        self.infer_cfg_argument_types(
            formal_input_tys,
            &expected_input_tys,
            &arguments,
            &disabled_arguments,
        );
        self.ctx
            .write_resolved_method_subst(method_call, new_subst, method_type);

        fn_sig.ret_type
    }

    pub(super) fn filter_assoc_items<T: AssocCallee>(
        &self,
        variants: Vec<T>,
        context: &AnyRsElement,
    ) -> Vec<T> {
        let db = self.db();
        let containing_mod = context.containing_mod(db);
        let variants = if variants.len() < 2 {
            variants
        } else {
            // 1. filter traits that are not imported
            TypeInferenceMarks::METHOD_PICK_TRAIT_SCOPE.hit();
            let mut trait_to_callee: FxIndexMap<PsiNode<RsTraitItem>, Vec<T>> =
                FxIndexMap::default();
            let mut filtered = Vec::new();
            for callee in &variants {
                match callee.source().required_trait_in_scope(db) {
                    Some(trait_) => trait_to_callee
                        .entry(trait_)
                        .or_default()
                        .push(callee.clone()),
                    // inherent impl
                    None => filtered.push(callee.clone()),
                }
            }
            for trait_ in filter_in_scope(
                db,
                trait_to_callee.keys().cloned().collect::<Vec<_>>(),
                context,
            ) {
                if let Some(callees) = trait_to_callee.swap_remove(&trait_) {
                    filtered.extend(callees);
                }
            }
            if filtered.is_empty() {
                TypeInferenceMarks::METHOD_PICK_TRAITS_OUT_OF_SCOPE.hit();
                variants
            } else {
                filtered
            }
        };
        // 2. filter non-visible (private) items
        let variants = single_or_filter(variants, |callee| {
            let source = callee.source();
            !matches!(source, TraitImplSource::ExplicitImpl(_))
                || !source.is_inherent()
                || containing_mod
                    .as_ref()
                    .is_none_or(|it| callee.is_visible_from(db, it))
        });
        // 3. Filter methods by trait bounds (try to select all obligations for each impl)
        single_or_filter(variants, |callee| {
            TypeInferenceMarks::METHOD_PICK_CHECK_BOUNDS.hit();
            self.ctx
                .can_evaluate_bounds(self.lookup, callee.source(), callee.self_ty())
        })
    }

    fn pick_single_method(
        &self,
        receiver: &Ty,
        variants: Vec<MethodResolveVariant>,
        method_call: &PsiNode<RsMethodCall>,
    ) -> Option<MethodPick> {
        let db = self.db();
        let items = self.items();
        let list = self.filter_assoc_items(variants, &any_element(method_call));

        // 4. Pick results matching receiver type
        TypeInferenceMarks::METHOD_PICK_DEREF_ORDER.hit();

        let mut autoderef = self.lookup.coercion_sequence(receiver.clone());

        let pick = |autoderef: &Autoderef<'_, '_>, ty: &Ty, borrow: Option<Mutability>| {
            let mut matching: Vec<&MethodResolveVariant> = list
                .iter()
                .filter(|it| {
                    it.element.self_parameter(db).is_some_and(|self_parameter| {
                        self_parameter_type_of_value(db, &self_parameter, &it.self_ty) == *ty
                    })
                })
                .collect();
            if matching.is_empty() {
                return Vec::new();
            }
            // Inherent candidates are probed before trait candidates at each step
            if matching.iter().any(|it| it.source.is_inherent()) {
                matching.retain(|it| it.source.is_inherent());
            }
            let autoderef_steps = autoderef.steps();
            let autoref_or_ptr_adjustment =
                borrow.map(|mutability| AutorefOrPtrAdjustment::Autoref {
                    mutability,
                    unsize: autoderef_steps
                        .last()
                        .is_some_and(|it| it.get_kind(db, items) == AutoderefKind::ArrayToSlice),
                });
            let autoderef_obligations = autoderef.obligations();
            matching
                .into_iter()
                .map(|it| {
                    MethodPick::from_with_method_self_ty(
                        it,
                        ty.clone(),
                        autoderef_steps.clone(),
                        autoref_or_ptr_adjustment,
                        autoderef_obligations.clone(),
                    )
                })
                .collect::<Vec<_>>()
        };

        // https://github.com/rust-lang/rust/blob/a646c912/src/librustc_typeck/check/method/probe.rs#L885
        let mut picked = None;
        while let Some(ty) = autoderef.next() {
            let mut picks = pick(&autoderef, &ty, None);
            // TODO do something with lifetimes
            if picks.is_empty() {
                let ref_ty = Ty::from(TyReference::new(ty.clone(), Mutability::Immutable));
                picks = pick(&autoderef, &ref_ty, Some(Mutability::Immutable));
            }
            if picks.is_empty() {
                let ref_ty = Ty::from(TyReference::new(ty.clone(), Mutability::Mutable));
                picks = pick(&autoderef, &ref_ty, Some(Mutability::Mutable));
            }
            if !picks.is_empty() {
                picked = Some(picks);
                break;
            }
        }
        let mut picked = picked.unwrap_or_else(|| match list.as_slice() {
            [single] => vec![MethodPick::from(single)],
            _ => Vec::new(),
        });

        match picked.len() {
            0 => None,
            1 => picked.pop(),
            _ => {
                // 5. Try to collapse multiple resolved methods of the same trait, e.g.
                // ```rust
                // trait Foo<T> { fn foo(&self, _: T) {} }
                // impl Foo<Bar> for S { fn foo(&self, _: Bar) {} }
                // impl Foo<Baz> for S { fn foo(&self, _: Baz) {} }
                // ```
                // In this case `picked` list contains 2 function defined in 2 impls.
                // We want to collapse them into the single function defined in the trait.
                // Specific impl will be selected later according to the method parameter type.
                let elements: Vec<PsiNode<RsFunction>> =
                    picked.iter().map(|it| it.element.clone()).collect();
                let function = self.collapse_to_trait(&elements)?;
                TypeInferenceMarks::METHOD_PICK_COLLAPSE_TRAITS.hit();
                let RsAbstractableOwner::Trait(trait_) = function.owner(db) else {
                    return None;
                };
                let first = picked.swap_remove(0);
                Some(MethodPick {
                    element: function,
                    source: TraitImplSource::Collapsed(trait_),
                    obligations: Vec::new(),
                    ..first
                })
            }
        }
    }

    fn unknown_ty_function(arity: usize) -> TyFunctionPointer {
        TyFunctionPointer::new(FnSig::new(
            vec![Ty::unknown(); arity],
            Ty::unknown(),
            Unsafety::Normal,
        ))
    }

    /// Infers the types of the arguments of a call: the cfg-enabled `arguments` matched with
    /// parameters (see [`match_cfg_arguments`]) against them, the rest and `disabled_arguments`
    /// without expectation.
    fn infer_cfg_argument_types(
        &mut self,
        formal_input_tys: &[Ty],
        expected_input_tys: &[Ty],
        arguments: &[CfgListElement<PsiNode<RsExpr>>],
        disabled_arguments: &[PsiNode<RsExpr>],
    ) {
        let (matched, unmatched) = match_cfg_arguments(arguments, formal_input_tys.len());
        self.infer_argument_types(formal_input_tys, expected_input_tys, &matched);
        for expr in unmatched.iter().chain(disabled_arguments) {
            self.infer_type(expr);
        }
    }

    fn infer_argument_types(
        &mut self,
        formal_input_tys: &[Ty],
        expected_input_tys: &[Ty],
        arg_exprs: &[PsiNode<RsExpr>],
    ) {
        let db = self.db();
        // We do this just like rustc, and comments copied from rustc too

        // We do this in a pretty awful way: first we typecheck any arguments
        // that are not closures, then we typecheck the closures. This is so
        // that we have more information about the types of arguments when we
        // typecheck the functions.
        for check_lambdas in [false, true] {
            // More awful hacks: before we check argument types, try to do
            // an "opportunistic" vtable resolution of any trait bounds on
            // the call. This helps coercions.
            if check_lambdas {
                self.select_obligations_where_possible();
            }

            for (index, expr) in arg_exprs.iter().enumerate() {
                let is_lambda = unwrap_paren_exprs(db, expr).kind() == SyntaxKind::LAMBDA_EXPR;
                if is_lambda != check_lambdas {
                    continue;
                }

                let formal_input_ty = formal_input_tys
                    .get(index)
                    .cloned()
                    .unwrap_or_else(Ty::unknown);
                let expected_input_ty = expected_input_tys
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| formal_input_ty.clone());

                let expectation = Expectation::rvalue_hint(db, expected_input_ty);
                let inferred_ty = self.infer_expr_type(expr, expectation.clone(), Needs::None);
                let coerced_ty = self.resolve_type_vars_with_obligations(
                    &expectation
                        .only_has_ty(self.ctx)
                        .unwrap_or_else(|| formal_input_ty.clone()),
                );
                self.coerce(&any_element(expr), inferred_ty.clone(), coerced_ty.clone());
                let _ = self.ctx.combine_types(&formal_input_ty, &coerced_ty);
                self.register_impl_trait_argument_bindings(&formal_input_ty, &inferred_ty);
            }
        }
    }

    /// For an `impl Trait` parameter type (possibly behind references), registers the
    /// associated type bindings of its bounds for the argument type, so that `I` is inferred
    /// from the argument of `fn new(iter: impl IntoIterator<IntoIter = I>)`.
    fn register_impl_trait_argument_bindings(&self, formal_ty: &Ty, arg_ty: &Ty) {
        let db = self.db();
        let formal_ty = self.ctx.resolve_type_vars_if_possible(formal_ty);
        let arg_ty = self.ctx.resolve_type_vars_if_possible(arg_ty);
        match (formal_ty.kind(), arg_ty.kind()) {
            (TyKind::Reference(formal), TyKind::Reference(arg)) => {
                self.register_impl_trait_argument_bindings(&formal.referenced, &arg.referenced);
            }
            (TyKind::Anon(anon), _) if anon.definition.is_some() && !arg_ty.is_unknown() => {
                for bound in anon
                    .traits
                    .iter()
                    .filter(|it| !it.assoc.is_empty())
                    .flat_map(|it| it.get_flatten_hierarchy(db, Some(&arg_ty)))
                {
                    let trait_ =
                        BoundElement::with_subst(bound.element.clone(), bound.subst.clone());
                    for (assoc_type, ty) in bound.assoc.iter() {
                        let is_own = matches!(
                            assoc_type.owner(db),
                            RsAbstractableOwner::Trait(owner) if owner == bound.element
                        );
                        if !is_own {
                            continue;
                        }
                        let projection_ty = TyProjection::value_of_with_trait(
                            db,
                            arg_ty.clone(),
                            trait_.clone(),
                            BoundElement::new(assoc_type.clone()),
                        );
                        self.ctx.fulfill.register_predicate_obligation(
                            self.ctx,
                            Obligation::from_predicate(Predicate::Projection {
                                projection_ty,
                                ty: ty.clone(),
                            }),
                        );
                    }
                }
            }
            _ => {}
        }
    }

    pub fn infer_const_argument_types(
        &mut self,
        const_parameters: &[PsiNode<RsConstParameter>],
        const_arguments: &[AnyRsElement],
    ) {
        let db = self.db();
        for (index, argument) in const_arguments.iter().enumerate() {
            let ty = const_parameters
                .get(index)
                .and_then(|it| it.type_reference(db))
                .map(|it| self.normalize_associated_types_in(&it.raw_type(db)))
                .unwrap_or_else(Ty::unknown);
            if let Some(expr) = argument.cast::<PsiNode<RsExpr>>() {
                self.infer_type_coercable_to(&expr, ty);
            } else if let Some(path_type) = argument.cast::<PsiNode<RsPathType>>() {
                let type_reference = path_type
                    .path(db)
                    .and_then(|it| it.reference(db))
                    .and_then(|it| it.resolve(db))
                    .and_then(|definition| {
                        if let Some(constant) = definition.cast::<PsiNode<RsConstant>>() {
                            constant
                                .type_reference(db)
                                .filter(|_| constant.is_const(db))
                        } else if let Some(parameter) =
                            definition.cast::<PsiNode<RsConstParameter>>()
                        {
                            parameter.type_reference(db)
                        } else {
                            None
                        }
                    });
                let argument_ty = type_reference
                    .map(|it| self.normalize_associated_types_in(&it.raw_type(db)))
                    .unwrap_or_else(Ty::unknown);
                self.coerce(argument, argument_ty, ty);
            }
        }
    }

    fn infer_field_expr_type(&mut self, receiver: Ty, field_lookup: &PsiNode<RsFieldLookup>) -> Ty {
        let db = self.db();
        let lookup = self.lookup;
        let syntax = field_lookup.syntax_node(db);
        if syntax.identifier().is_some_and(|it| it.text() == "await")
            && field_lookup.is_at_least_edition_2018(db)
        {
            return self.register(lookup.lookup_future_output_ty(&receiver, false));
        }

        let variants =
            resolve_field_lookup_reference_with_receiver_type(db, lookup, &receiver, field_lookup);
        self.ctx.write_resolved_field(
            field_lookup,
            variants.iter().map(|it| it.element.clone()).collect(),
        );
        let receiver_expr = field_lookup.parent_dot_expr(db).expr(db);
        let Some(field) = variants.into_iter().next() else {
            let mut autoderef = lookup.coercion_sequence(receiver);
            while let Some(ty) = autoderef.next() {
                let TyKind::Tuple(tuple) = ty.kind() else {
                    continue;
                };
                self.ctx
                    .fulfill
                    .register_predicate_obligations(self.ctx, autoderef.obligations());
                if let Some(receiver_expr) = &receiver_expr {
                    self.ctx.apply_adjustments(
                        &any_element(receiver_expr),
                        autoderef.steps().to_adjustments(db, self.items()),
                    );
                }
                let Some(field_index) = syntax
                    .integer_literal()
                    .and_then(|it| it.text().parse::<usize>().ok())
                else {
                    return Ty::unknown();
                };
                return tuple
                    .types
                    .get(field_index)
                    .cloned()
                    .unwrap_or_else(Ty::unknown);
            }
            return Ty::unknown();
        };
        self.ctx
            .fulfill
            .register_predicate_obligations(self.ctx, field.obligations.clone());
        if let Some(receiver_expr) = &receiver_expr {
            self.ctx.apply_adjustments(
                &any_element(receiver_expr),
                field.deref_steps.to_adjustments(db, self.items()),
            );
        }

        let raw = raw_type_or_unknown(
            db,
            field
                .element
                .cast::<AnyRsFieldDecl>()
                .and_then(|it| it.type_reference(db)),
        );
        self.normalize_associated_types_deeply(
            &raw.substitute(&field.self_ty.type_parameter_values(db)),
        )
    }

    pub(super) fn infer_dot_expr_type(
        &mut self,
        expr: &PsiNode<RsDotExpr>,
        expected: Expectation,
    ) -> Ty {
        let db = self.db();
        let receiver = match expr.expr(db) {
            Some(receiver) => self.infer_type(&receiver),
            None => Ty::unknown(),
        };
        let receiver = self.resolve_type_vars_with_obligations(&receiver);
        let syntax = expr.syntax_node(db);
        if let Some(method_call) = syntax.method_call() {
            self.infer_method_call_expr_type(receiver, &PsiNode::new(method_call), expected)
        } else if let Some(field_lookup) = syntax.field_lookup() {
            self.infer_field_expr_type(receiver, &PsiNode::new(field_lookup))
        } else {
            Ty::unknown()
        }
    }
}

/// A method or an associated item candidate, filtered by [`RsTypeInferenceWalker`] the same way
/// whether it comes from a path or from a method call.
pub(super) trait AssocCallee: Clone {
    fn self_ty(&self) -> &Ty;

    fn source(&self) -> &TraitImplSource;

    fn is_visible_from(&self, db: &RoverDb, mod_: &AnyRsMod) -> bool;
}

impl AssocCallee for AssocItemScopeEntry {
    fn self_ty(&self) -> &Ty {
        &self.self_ty
    }

    fn source(&self) -> &TraitImplSource {
        &self.source
    }

    fn is_visible_from(&self, db: &RoverDb, mod_: &AnyRsMod) -> bool {
        self.element.is_visible_from(db, mod_)
    }
}

impl AssocCallee for MethodResolveVariant {
    fn self_ty(&self) -> &Ty {
        &self.self_ty
    }

    fn source(&self) -> &TraitImplSource {
        &self.source
    }

    fn is_visible_from(&self, db: &RoverDb, mod_: &AnyRsMod) -> bool {
        self.element.is_visible_from(db, mod_)
    }
}

pub trait TypeInferenceWalkerRsSelfParameterExt {
    /// The type of `self` inside the function.
    fn type_of_value(&self, db: &RoverDb) -> Ty;
}

impl TypeInferenceWalkerRsSelfParameterExt for PsiNode<RsSelfParameter> {
    fn type_of_value(&self, db: &RoverDb) -> Ty {
        let self_type = TypeInferenceWalkerRsFunctionExt::self_type(&self.parent_function(db), db)
            .unwrap_or_else(Ty::unknown);
        self_parameter_type_of_value(db, self, &self_type)
    }
}

fn self_parameter_type_of_value(
    db: &RoverDb,
    self_parameter: &PsiNode<RsSelfParameter>,
    self_type: &Ty,
) -> Ty {
    if self_parameter.is_explicit_type(db) {
        // self: Self, self: &Self, self: &mut Self, self: Box<Self>
        let formal_self_ty = raw_type_or_unknown(db, self_parameter.type_reference(db));
        let owner_impl_ty = match self_parameter.parent_function(db).owner(db) {
            RsAbstractableOwner::Impl { impl_, .. } => {
                impl_.type_reference(db).map(|it| it.raw_type(db))
            }
            _ => None,
        };
        return match owner_impl_ty {
            // In `impl`s, `Self` type has already been replaced with `impl`'s formal self ty.
            // Let's replace it to the actual receiver type
            Some(owner_impl_ty) => formal_self_ty.fold_with(&mut SelfTypeReplacer {
                owner_impl_ty,
                self_type: self_type.clone(),
            }),
            None => {
                let subst = FxIndexMap::from_iter([(TyTypeParameter::self_(), self_type.clone())]);
                formal_self_ty.substitute(&subst.to_type_subst())
            }
        };
    }

    // self, &self, &mut self
    if self_parameter.is_ref(db) {
        Ty::from(TyReference {
            referenced: self_type.clone(),
            mutability: self_parameter.mutability(db),
            region: self_parameter.lifetime(db).resolve(db),
            aliased_by: None,
        })
    } else {
        self_type.clone()
    }
}

/// Replaces the types equivalent to the formal self type of an impl with the actual receiver
/// type.
struct SelfTypeReplacer {
    owner_impl_ty: Ty,
    self_type: Ty,
}

impl TypeFolder for SelfTypeReplacer {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        if ty.is_equivalent_to(Some(&self.owner_impl_ty)) {
            self.self_type.clone()
        } else {
            ty.super_fold_with(self)
        }
    }
}

/// `list` itself if it has less than two items, the items matching `predicate` otherwise.
pub(super) fn single_or_filter<T>(list: Vec<T>, mut predicate: impl FnMut(&T) -> bool) -> Vec<T> {
    if list.len() < 2 {
        list
    } else {
        list.into_iter().filter(|it| predicate(it)).collect()
    }
}
