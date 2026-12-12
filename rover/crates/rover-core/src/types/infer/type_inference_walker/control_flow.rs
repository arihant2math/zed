//! Inference of loops, conditionals, `match`, `?`, `return`, `break`, `let` and closures.

use super::*;

impl<'a, 'db> RsTypeInferenceWalker<'a, 'db> {
    pub(super) fn infer_loop_expr_type(&mut self, expr: &PsiNode<RsLoopExpr>) -> Ty {
        if let Some(block) = expr.block(self.db()) {
            self.infer_block_type(&block, Expectation::NoExpectation, false);
        }
        self.infer_labeled_expr_type(
            &AnyRsLabeledExpression::from(expr.clone()),
            Ty::never(),
            false,
        )
    }

    pub(super) fn infer_labeled_expr_type(
        &mut self,
        expr: &AnyRsLabeledExpression,
        base_type: Ty,
        match_only_by_label: bool,
    ) -> Ty {
        let db = self.db();
        let ctx = self.ctx;
        let mut returning_types = vec![base_type];
        let label = if RsLabeledExpression::block(expr, db).is_none_or(|it| !it.is_stub_based()) {
            expr.label_decl(db).and_then(|it| it.name(db))
        } else {
            None
        };

        if label.is_some() || !match_only_by_label {
            expr.process_break_exprs(
                db,
                label.as_deref(),
                match_only_by_label,
                &mut |break_expr| {
                    returning_types.push(
                        break_expr
                            .expr(db)
                            .map(|it| ctx.get_expr_type(&it))
                            .unwrap_or_else(Ty::unit),
                    );
                },
            );
        }
        self.get_more_complete_type(&returning_types)
    }

    pub(super) fn infer_for_expr_type(&mut self, expr: &PsiNode<RsForExpr>) -> Ty {
        let db = self.db();
        let expr_ty = match expr.expr(db) {
            Some(iterable) => self.infer_type(&iterable),
            None => Ty::unknown(),
        };
        let expr_ty = self.resolve_type_vars_with_obligations(&expr_ty);
        let item_ty = match self.lookup.find_iterator_item_type(&expr_ty) {
            Some(it) => self.register(it),
            None => Ty::unknown(),
        };
        let item_ty = self.resolve_type_vars_with_obligations(&item_ty);
        if let Some(pat) = expr.syntax_node(db).pat() {
            self.extract_pat_bindings(&PsiNode::new(pat), item_ty);
        }
        if let Some(block) = expr.block(db) {
            self.infer_block_type(&block, Expectation::NoExpectation, false);
        }
        Ty::unit()
    }

    pub(super) fn infer_while_expr_type(&mut self, expr: &PsiNode<RsWhileExpr>) -> Ty {
        let db = self.db();
        if let Some(condition) = expr.syntax_node(db).condition().and_then(|it| it.expr()) {
            self.infer_expr_type_expected_ty(&PsiNode::new(condition), Some(Ty::bool()));
        }
        if let Some(block) = expr.block(db) {
            self.infer_block_type(&block, Expectation::NoExpectation, false);
        }
        Ty::unit()
    }

    pub(super) fn infer_match_expr_type(
        &mut self,
        expr: &PsiNode<RsMatchExpr>,
        expected: Expectation,
    ) -> Ty {
        let db = self.db();
        let matching_expr_ty = match expr.expr(db) {
            Some(matching_expr) => self.infer_type(&matching_expr),
            None => Ty::unknown(),
        };
        let matching_expr_ty = self.resolve_type_vars_with_obligations(&matching_expr_ty);
        let arms = expr.arms(db);
        let mut arm_exprs = Vec::new();
        for arm in &arms {
            let arm = arm.syntax_node(db);
            if let Some(pat) = arm.pat() {
                self.extract_pat_bindings(&PsiNode::new(pat), matching_expr_ty.clone());
            }
            if let Some(arm_expr) = arm.expr().map(PsiNode::new) {
                self.infer_expr_type(&arm_expr, expected.clone(), Needs::None);
                arm_exprs.push(arm_expr);
            }
            if let Some(guard) = arm.match_arm_guard().and_then(|it| it.expr()) {
                self.infer_expr_type_expected_ty(&PsiNode::new(guard), Some(Ty::bool()));
            }
        }

        let arm_tys: Vec<Ty> = arm_exprs
            .iter()
            .map(|it| self.ctx.get_expr_type(it))
            .collect();
        self.get_more_complete_type(&arm_tys)
    }

    pub(super) fn infer_if_expr_type(
        &mut self,
        expr: &PsiNode<RsIfExpr>,
        expected: Expectation,
    ) -> Ty {
        let db = self.db();
        let syntax = expr.syntax_node(db);
        if let Some(condition) = syntax.condition().and_then(|it| it.expr()) {
            self.infer_expr_type_expected_ty(&PsiNode::new(condition), Some(Ty::bool()));
        }
        let mut block_tys = Vec::new();
        if let Some(block) = expr.block(db) {
            block_tys.push(self.infer_block_type(&block, expected.clone(), false));
        }
        let else_branch = syntax.else_branch();
        if let Some(else_branch) = &else_branch {
            if let Some(if_expr) = else_branch.if_expr() {
                block_tys.push(self.infer_expr_type(
                    &PsiNode::new(RsExpr::IfExpr(if_expr)),
                    expected.clone(),
                    Needs::None,
                ));
            }
            if let Some(block) = else_branch.block() {
                block_tys.push(self.infer_block_type(&PsiNode::new(block), expected, false));
            }
        }
        if else_branch.is_none() {
            Ty::unit()
        } else {
            self.get_more_complete_type(&block_tys)
        }
    }

    pub(super) fn infer_try_expr_type(&mut self, expr: &PsiNode<RsTryExpr>) -> Ty {
        let db = self.db();
        let base = match expr.expr(db) {
            Some(inner) => self.infer_type(&inner),
            None => Ty::unknown(),
        };
        let base = self.resolve_type_vars_with_obligations(&base);
        let TyKind::Adt(adt) = base.kind() else {
            return Ty::unknown();
        };
        let items = self.items();
        if items.result(db).as_ref() == Some(&adt.item)
            || items.option(db).as_ref() == Some(&adt.item)
        {
            TypeInferenceMarks::QUESTION_OPERATOR.hit();
            return adt
                .type_arguments
                .first()
                .cloned()
                .unwrap_or_else(Ty::unknown);
        }
        let Some(try_item) = items.try_(db) else {
            return Ty::unknown();
        };
        let Some(ok_type) = find_try_output_type(db, &try_item) else {
            return Ty::unknown();
        };
        let projection = TyProjection::value_of_with_trait(
            db,
            base.clone(),
            BoundElement::new(try_item),
            BoundElement::new(ok_type),
        );
        self.register(
            self.ctx
                .normalize_associated_types_in(self.lookup, &Ty::from(projection), 0),
        )
    }

    pub(super) fn infer_lambda_expr_type(
        &mut self,
        expr: &PsiNode<RsLambdaExpr>,
        expected: Expectation,
    ) -> Ty {
        let db = self.db();
        let params = expr.value_parameters(db);
        let expected_fn_sig = expected
            .ty_as_nullable(self.ctx)
            .and_then(|it| self.deduce_lambda_type(&it))
            .and_then(|it| fn_sig_of(&it).cloned())
            .unwrap_or_else(|| {
                FnSig::new(
                    params.iter().map(|_| TyInfer::ty_var(None)).collect(),
                    Ty::unknown(),
                    Unsafety::Normal,
                )
            });
        let mut param_types = Vec::with_capacity(params.len());
        for (expected_arg, param) in
            infinite_with_ty_unknown(expected_fn_sig.param_types.iter().cloned()).zip(&params)
        {
            let param_ty = param
                .type_reference(db)
                .map(|it| self.normalize_associated_types_in(&it.raw_type(db)))
                .unwrap_or(expected_arg);
            if let Some(pat) = param.syntax_node(db).pat() {
                self.extract_pat_bindings(&PsiNode::new(pat), param_ty.clone());
            }
            param_types.push(param_ty);
        }
        let is_async = expr.is_async(db);
        let expected_ret_ty = expr
            .ret_type(db)
            .and_then(|it| it.type_reference(db))
            .map(|it| self.normalize_associated_types_in(&it.raw_type(db)))
            .or_else(|| {
                let ret_ty = &expected_fn_sig.ret_type;
                if is_async {
                    self.expected_future_output(ret_ty)
                } else {
                    Some(ret_ty.clone()).filter(|it| !it.is_unknown())
                }
            });
        let is_fresh_ret_ty = expected_ret_ty.is_none();
        let ret_ty = expected_ret_ty.unwrap_or_else(|| TyInfer::ty_var(None));

        let mut lambda_body_context =
            RsTypeInferenceWalker::new(self.ctx, self.lookup, ret_ty.clone());
        if let Some(body) = expr.expr(db) {
            lambda_body_context.infer_lambda_body(&body);
        }
        let is_default_ret_ty = is_fresh_ret_ty
            && matches!(
                ret_ty.kind(),
                TyKind::Infer(TyInfer::TyVar(var)) if !self.ctx.is_type_var_affected(var)
            );
        let actual_ret_ty = if is_default_ret_ty {
            Ty::unit()
        } else {
            ret_ty
        };

        match lambda_body_context.yield_ty {
            None => {
                let ret_ty = if is_async {
                    self.items().make_future(db, actual_ret_ty)
                } else {
                    actual_ret_ty
                };
                Ty::from(TyClosure::new(
                    expr.clone(),
                    FnSig::new(param_types, ret_ty, Unsafety::Normal),
                ))
            }
            Some(yield_ty) => make_generator(db, self.items(), yield_ty, actual_ret_ty),
        }
    }

    /// The output an async lambda body is expected to have when the lambda is expected to return
    /// `expected_ret_ty`: the `Output` of an expected `impl Future`, e.g. of an `AsyncFn` bound.
    fn expected_future_output(&self, expected_ret_ty: &Ty) -> Option<Ty> {
        let db = self.db();
        let expected_ret_ty = self.ctx.resolve_type_vars_if_possible(expected_ret_ty);
        let TyKind::Anon(anon) = expected_ret_ty.kind() else {
            return None;
        };
        let future_trait = self.items().future(db)?;
        let output = future_trait.find_associated_type(db, "Output")?;
        anon.traits
            .iter()
            .find(|it| it.element == future_trait)?
            .assoc
            .get(&output)
            .filter(|it| !it.is_unknown())
            .cloned()
    }

    /// The function type (`TyFunctionDef`, `TyFunctionPointer` or `TyClosure`) a lambda is
    /// expected to have.
    fn deduce_lambda_type(&self, expected: &Ty) -> Option<Ty> {
        let db = self.db();
        let items = self.items();
        let is_fn_trait = |trait_: &PsiNode<RsTraitItem>| items.is_fn_like_trait(db, trait_);
        match expected.kind() {
            TyKind::Infer(TyInfer::TyVar(_)) => self
                .ctx
                .fulfill
                .pending_obligations()
                .into_iter()
                .find_map(|it| match it.obligation.predicate {
                    Predicate::Trait { trait_, .. }
                        if trait_.self_ty == *expected && is_fn_trait(&trait_.trait_.element) =>
                    {
                        Some(trait_)
                    }
                    _ => None,
                })
                .and_then(|it| self.lookup.as_ty_function_bound_element(&it.trait_)),
            TyKind::TraitObject(trait_object) => trait_object
                .traits
                .iter()
                .find(|it| is_fn_trait(&it.element))
                .or_else(|| trait_object.traits.first())
                .and_then(|it| self.lookup.as_ty_function_bound_element(it)),
            TyKind::FunctionDef(_) | TyKind::FunctionPointer(_) | TyKind::Closure(_) => {
                Some(expected.clone())
            }
            TyKind::Anon(anon) => anon
                .traits
                .iter()
                .find(|it| is_fn_trait(&it.element))
                .and_then(|it| self.lookup.as_ty_function_bound_element(it)),
            _ => None,
        }
    }

    pub(super) fn infer_yield_expr_type(&mut self, expr: &PsiNode<RsYieldExpr>) -> Ty {
        let yielded = expr.expr(self.db());
        match self.yield_ty.clone() {
            None => {
                let yield_ty = yielded.map(|it| self.infer_type(&it));
                self.yield_ty = yield_ty;
            }
            Some(old_yield_ty) => {
                if let Some(yielded) = yielded {
                    self.infer_type_coercable_to(&yielded, old_yield_ty);
                }
            }
        }
        Ty::unit()
    }

    pub(super) fn infer_ret_expr_type(&mut self, expr: &PsiNode<RsRetExpr>) -> Ty {
        if let Some(returned) = expr.expr(self.db()) {
            let return_ty = self.return_ty.clone();
            self.infer_type_coercable_to(&returned, return_ty);
        }
        Ty::never()
    }

    pub(super) fn infer_break_expr_type(&mut self, expr: &PsiNode<RsBreakExpr>) -> Ty {
        if let Some(value) = expr.expr(self.db()) {
            self.infer_type(&value);
        }
        Ty::never()
    }

    pub(super) fn infer_let_expr_type(&mut self, let_expr: &PsiNode<RsLetExpr>) -> Ty {
        let db = self.db();
        let expr_ty = let_expr.expr(db).map(|it| {
            let ty = self.infer_type(&it);
            // A diverging scrutinee (`if let Some(x) = return`) is coerced to the type of the
            // pattern, which is then inferred from the pattern itself.
            let ty = if ty.is_never() {
                let pat_ty = TyInfer::ty_var(None);
                self.coerce(&any_element(&it), ty, pat_ty.clone());
                pat_ty
            } else {
                ty
            };
            self.resolve_type_vars_with_obligations(&ty)
        });
        if let Some(pat) = let_expr.syntax_node(db).pat() {
            self.extract_pat_bindings(&PsiNode::new(pat), expr_ty.unwrap_or_else(Ty::unknown));
        }
        Ty::bool()
    }
}
