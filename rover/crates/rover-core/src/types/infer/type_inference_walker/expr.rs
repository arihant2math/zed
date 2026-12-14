//! Inference of literal, struct, operator, range, index and array expressions.

use super::*;

impl<'a, 'db> RsTypeInferenceWalker<'a, 'db> {
    pub(super) fn infer_lit_expr_type(
        &mut self,
        expr: &PsiNode<RsLitExpr>,
        expected: Expectation,
    ) -> Ty {
        let db = self.db();
        match expr.stub_kind(db) {
            Some(RsStubLiteralKind::Boolean(_)) => Ty::bool(),
            Some(RsStubLiteralKind::Char { is_byte, .. }) => {
                if is_byte {
                    Ty::integer(TyInteger::U8)
                } else {
                    Ty::char()
                }
            }
            // TODO infer the actual lifetime
            Some(RsStubLiteralKind::String {
                value,
                is_byte,
                is_c_str,
            }) => {
                if is_byte {
                    let const_ = value
                        .map(|value| usize_const(value.chars().count()))
                        .unwrap_or_else(Const::unknown);
                    static_ref(Ty::from(TyArray::new(Ty::integer(TyInteger::U8), const_)))
                } else if is_c_str {
                    static_ref(declared_type_of(db, expr.known_items(db).c_str(db)))
                } else {
                    static_ref(Ty::str())
                }
            }
            Some(RsStubLiteralKind::Integer { ty, .. }) => {
                if let Some(ty) = ty.and_then(TyInteger::from_name) {
                    return Ty::integer(ty);
                }
                match expected.ty_as_nullable(self.ctx) {
                    Some(ety) => match ety.kind() {
                        TyKind::Integer(..) => ety.clone(),
                        TyKind::Char(_) => Ty::integer(TyInteger::U8),
                        TyKind::Pointer(_)
                        | TyKind::FunctionDef(_)
                        | TyKind::FunctionPointer(_)
                        | TyKind::Closure(_) => Ty::integer(TyInteger::USize),
                        _ => TyInfer::int_var(),
                    },
                    None => TyInfer::int_var(),
                }
            }
            Some(RsStubLiteralKind::Float { ty, .. }) => ty
                .and_then(TyFloat::from_name)
                .map(Ty::float)
                .or_else(|| {
                    expected
                        .ty_as_nullable(self.ctx)
                        .filter(|it| matches!(it.kind(), TyKind::Float(..)))
                })
                .unwrap_or_else(TyInfer::float_var),
            None => Ty::unknown(),
        }
    }

    pub(super) fn infer_struct_literal_type(
        &mut self,
        expr: &PsiNode<RsStructLiteral>,
        expected: Expectation,
    ) -> Ty {
        let db = self.db();
        let body = expr.syntax_node(db).struct_literal_body();
        let (fields, disabled_fields) = struct_literal_fields(db, expr);
        let update_expr = body.and_then(|it| it.expr()).map(PsiNode::new);

        let reference = expr.path(db).and_then(|it| it.reference(db));
        let bound_element = reference.as_ref().and_then(|reference| {
            let bound_element = reference.advanced_deep_resolve(db)?;
            let alias_generics = reference
                .resolve(db)
                .and_then(|it| it.cast::<PsiNode<RsTypeAlias>>())
                .map(|alias| fresh_generics(db, &AnyRsGenericDeclaration::from(alias)));
            Some(match alias_generics {
                Some(alias_generics) => BoundElement {
                    subst: bound_element.subst.substitute_in_values(&alias_generics),
                    ..bound_element
                },
                None => bound_element,
            })
        });

        let Some(BoundElement { element, subst, .. }) = bound_element else {
            for field in fields.iter().chain(&disabled_fields) {
                if let Some(field_expr) = field.syntax_node(db).expr() {
                    self.infer_type(&PsiNode::new(field_expr));
                }
            }
            // Handle struct update syntax { ..expression }
            if let Some(update_expr) = update_expr {
                self.infer_type(&update_expr);
            }
            return Ty::unknown();
        };

        let struct_item = element.cast::<PsiNode<RsStructItem>>();
        let enum_item = element
            .cast::<PsiNode<RsEnumVariant>>()
            .map(|it| it.parent_enum(db));
        let generic_declaration = struct_item
            .clone()
            .map(AnyRsGenericDeclaration::from)
            .or_else(|| enum_item.clone().map(AnyRsGenericDeclaration::from));

        let type_parameters = generic_declaration
            .map(|it| self.instantiate_bounds(&it))
            .unwrap_or_else(Substitution::empty);
        self.unify_subst(&subst, &type_parameters);
        if let Some(ty) = expected.only_has_ty(self.ctx) {
            self.unify_subst(&type_parameters, &ty.type_parameter_values(db));
        }

        let ty = match (&struct_item, &enum_item) {
            (Some(struct_item), _) => struct_item.declared_type(db),
            (None, Some(enum_item)) => enum_item.declared_type(db),
            (None, None) => Ty::unknown(),
        }
        .substitute(&type_parameters);

        self.infer_struct_type_arguments(&fields, &type_parameters);

        if struct_item.is_some_and(|it| it.struct_kind(db) == RsStructKind::Union)
            && fields.len() != 1
        {
            let fixes = fields
                .iter()
                .map(|field| FixDescriptor::RemoveStructLiteralField {
                    field: field.clone(),
                    removing_field_name: format!("`{}`", field.text(db)),
                })
                .collect();
            self.ctx.add_diagnostic(RsDiagnostic::new(
                expr.node_key(),
                RsDiagnosticKind::UnionExprWithWrongFieldCount { fixes },
            ));
        }

        // Handle struct update syntax { ..expression }
        if let Some(update_expr) = update_expr {
            self.infer_type_coercable_to(&update_expr, ty.clone());
        }
        for field in &disabled_fields {
            if let Some(field_expr) = field.syntax_node(db).expr() {
                self.infer_type(&PsiNode::new(field_expr));
            }
        }

        ty
    }

    fn infer_struct_type_arguments(
        &mut self,
        fields: &[PsiNode<RsStructLiteralField>],
        type_parameters: &Substitution,
    ) {
        let db = self.db();
        for field in fields {
            let field_ty = self
                .struct_literal_field_type(field)
                .substitute(type_parameters);
            match field.syntax_node(db).expr() {
                Some(expr) => {
                    self.infer_type_coercable_to(&PsiNode::new(expr), field_ty);
                }
                None => {
                    let binding_ty = field
                        .resolve_to_binding(db)
                        .map(|it| self.ctx.get_binding_type(db, &it))
                        .unwrap_or_else(Ty::unknown);
                    self.coerce(&any_element(field), binding_ty, field_ty);
                }
            }
        }
    }

    pub(super) fn infer_tuple_expr_type(
        &mut self,
        expr: &PsiNode<RsTupleExpr>,
        expected: Expectation,
    ) -> Ty {
        let fields = expected.only_has_ty(self.ctx).and_then(|it| {
            match self.resolve_type_vars_with_obligations(&it).kind() {
                TyKind::Tuple(tuple) => Some(tuple.types.clone()),
                _ => None,
            }
        });
        let types = self.infer_expr_list(&expr.expr_list(self.db()), fields.as_deref());
        if types.is_empty() {
            Ty::unit()
        } else {
            Ty::from(TyTuple::new(types))
        }
    }

    fn infer_expr_list(&mut self, exprs: &[PsiNode<RsExpr>], expected: Option<&[Ty]>) -> Vec<Ty> {
        let extended = infinite_with_ty_unknown(expected.unwrap_or_default().iter().cloned());
        exprs
            .iter()
            .zip(extended)
            .map(|(expr, ty)| self.infer_type_coercable_to(expr, ty))
            .collect()
    }

    pub(super) fn infer_cast_expr_type(&mut self, expr: &PsiNode<RsCastExpr>) -> Ty {
        let db = self.db();
        if let Some(inner) = expr.expr(db) {
            self.infer_type(&inner);
        }
        expr.type_reference(db)
            .map(|it| self.normalize_associated_types_in(&it.raw_type(db)))
            .unwrap_or_else(Ty::unknown)
    }

    pub(super) fn infer_unary_expr_type(
        &mut self,
        expr: &PsiNode<RsUnaryExpr>,
        expected: Expectation,
    ) -> Ty {
        let db = self.db();
        let Some(inner_expr) = expr.expr(db) else {
            return Ty::unknown();
        };
        match expr.operator_type(db) {
            UnaryOperator::Ref => self.infer_ref_type(
                &inner_expr,
                expected,
                Mutability::Immutable,
                BorrowKind::Ref,
            ),
            UnaryOperator::RefMut => {
                self.infer_ref_type(&inner_expr, expected, Mutability::Mutable, BorrowKind::Ref)
            }
            UnaryOperator::RawRefConst => self.infer_ref_type(
                &inner_expr,
                expected,
                Mutability::Immutable,
                BorrowKind::Raw,
            ),
            UnaryOperator::RawRefMut => {
                self.infer_ref_type(&inner_expr, expected, Mutability::Mutable, BorrowKind::Raw)
            }
            UnaryOperator::Deref => self.infer_deref_expr_type(expr, &inner_expr),
            op @ (UnaryOperator::Minus | UnaryOperator::Not) => {
                let operand_ty = self.infer_expr_type(&inner_expr, expected, Needs::None);
                self.infer_unop_output_type(operand_ty, op == UnaryOperator::Not)
            }
            UnaryOperator::Box => {
                let box_ = self.items().box_(db);
                let expected_inner = expected
                    .ty_as_nullable(self.ctx)
                    .and_then(|ty| match ty.kind() {
                        TyKind::Adt(adt) if box_.as_ref() == Some(&adt.item) => {
                            adt.type_arguments.first().cloned()
                        }
                        _ => None,
                    })
                    .map(|it| Expectation::rvalue_hint(db, it))
                    .unwrap_or(Expectation::NoExpectation);
                let inner_ty = self.infer_expr_type(&inner_expr, expected_inner, Needs::None);
                make_box(db, self.items(), inner_ty)
            }
        }
    }

    /// The type of `!operand` (`is_not`) or `-operand`: the operand type for built-in operands, else
    /// the `Output` of the overloaded `Not`/`Neg` impl (e.g. `bool` for `!x` with `x: &bool`).
    fn infer_unop_output_type(&mut self, operand_ty: Ty, is_not: bool) -> Ty {
        let resolved = self.resolve_type_vars_with_obligations(&operand_ty);
        let is_builtin = resolved.is_integral()
            || resolved.is_float()
            || is_not && matches!(resolved.kind(), TyKind::Bool(_));
        if is_builtin || resolved.is_unknown() || matches!(resolved.kind(), TyKind::Infer(_)) {
            return operand_ty;
        }
        let lang_item = if is_not { "not" } else { "neg" };
        match self.lookup.find_unary_op_output_type(&resolved, lang_item) {
            Some(output) => self.register(output),
            None => operand_ty,
        }
    }

    pub(super) fn infer_prefix_inc_expr_type(
        &mut self,
        expr: &PsiNode<RsPrefixIncExpr>,
        expected: Expectation,
    ) -> Ty {
        match expr.expr(self.db()) {
            Some(inner) => self.infer_expr_type(&inner, expected, Needs::None),
            None => Ty::unknown(),
        }
    }

    pub(super) fn infer_postfix_inc_expr_type(
        &mut self,
        expr: &PsiNode<RsPostfixIncExpr>,
        expected: Expectation,
    ) -> Ty {
        match expr.expr(self.db()) {
            Some(inner) => self.infer_expr_type(&inner, expected, Needs::None),
            None => Ty::unknown(),
        }
    }

    pub(super) fn infer_postfix_dec_expr_type(
        &mut self,
        expr: &PsiNode<RsPostfixDecExpr>,
        expected: Expectation,
    ) -> Ty {
        match expr.expr(self.db()) {
            Some(inner) => self.infer_expr_type(&inner, expected, Needs::None),
            None => Ty::unknown(),
        }
    }

    fn infer_deref_expr_type(
        &mut self,
        expr: &PsiNode<RsUnaryExpr>,
        operand_expr: &PsiNode<RsExpr>,
    ) -> Ty {
        let db = self.db();
        // expectation must NOT be used for deref
        let operand_ty = self.infer_type(operand_expr);
        let operand_ty = self.resolve_type_vars_with_obligations(&operand_ty);
        if let Some((ty, _)) = operand_ty.builtin_deref(db, Some(self.items()), true) {
            return ty;
        }
        let Some(overloaded_deref) = self.lookup.deref(&operand_ty) else {
            if !operand_ty.is_unknown() {
                self.ctx.add_diagnostic(RsDiagnostic::new(
                    expr.node_key(),
                    RsDiagnosticKind::DerefError { ty: operand_ty },
                ));
            }
            return Ty::unknown();
        };
        // Adjust self type before calling `Deref::deref`
        self.ctx.apply_adjustment(
            &any_element(operand_expr),
            Adjustment::borrow_reference(TyReference::new(operand_ty, Mutability::Immutable)),
        );
        self.ctx.write_overloaded_operator(&as_expr(expr));
        self.register(overloaded_deref)
    }

    fn infer_ref_type(
        &mut self,
        expr: &PsiNode<RsExpr>,
        expected: Expectation,
        mutable: Mutability,
        kind: BorrowKind,
    ) -> Ty {
        let db = self.db();
        let hint = match expected.only_has_ty(self.ctx) {
            Some(ty) => {
                let referenced = match ty.kind() {
                    TyKind::Reference(it) => Some(it.referenced.clone()),
                    TyKind::Pointer(it) => Some(it.referenced.clone()),
                    _ => None,
                };
                match referenced {
                    Some(referenced) => {
                        let is_place = match expr.kind() {
                            SyntaxKind::PATH_EXPR | SyntaxKind::INDEX_EXPR => true,
                            SyntaxKind::UNARY_EXPR => {
                                downcast::<RsUnaryExpr>(expr).operator_type(db)
                                    == UnaryOperator::Deref
                            }
                            SyntaxKind::DOT_EXPR => downcast::<RsDotExpr>(expr)
                                .syntax_node(db)
                                .field_lookup()
                                .is_some(),
                            _ => false,
                        };
                        if is_place {
                            Expectation::ExpectHasType(referenced)
                        } else {
                            Expectation::rvalue_hint(db, referenced)
                        }
                    }
                    None => Expectation::NoExpectation,
                }
            }
            None => Expectation::NoExpectation,
        };

        let ty = self.infer_expr_type(expr, hint, Needs::maybe_mut_place(mutable));

        // TODO infer the actual lifetime
        match kind {
            BorrowKind::Ref => Ty::from(TyReference::new(ty, mutable)),
            BorrowKind::Raw => Ty::from(TyPointer::new(ty, mutable)),
        }
    }

    pub(super) fn infer_binary_expr_type(&mut self, expr: &PsiNode<RsBinaryExpr>) -> Ty {
        let db = self.db();
        let op = expr.operator_type(db);
        let Some(left) = expr.left(db) else {
            return Ty::unknown();
        };
        let right = expr.right(db);
        let lhs_needs = if matches!(op, BinaryOperator::Assignment(_)) {
            Needs::MutPlace
        } else {
            Needs::None
        };
        let lhs_type = self.infer_expr_type(&left, Expectation::NoExpectation, lhs_needs);
        let lhs_type = self.resolve_type_vars_with_obligations(&lhs_type);
        let (rhs_type, ret_ty) = match op {
            BinaryOperator::Bool(BoolOp::Equality(_) | BoolOp::Comparison(_)) => {
                let rhs_type_var = TyInfer::ty_var(None);
                self.enforce_overloaded_binop_types(&lhs_type, &rhs_type_var, op);
                let rhs_type = self.infer_rhs_type_coercable_to(right.as_ref(), rhs_type_var);

                let lhs_adjustment = Adjustment::borrow_reference(TyReference::new(
                    lhs_type.clone(),
                    Mutability::Immutable,
                ));
                self.ctx
                    .apply_adjustment(&any_element(&left), lhs_adjustment);

                let rhs_adjustment = Adjustment::borrow_reference(TyReference::new(
                    rhs_type.clone(),
                    Mutability::Immutable,
                ));
                if let Some(right) = &right {
                    self.ctx
                        .apply_adjustment(&any_element(right), rhs_adjustment);
                }

                (rhs_type, Ty::bool())
            }
            BinaryOperator::Bool(BoolOp::Logic(_)) => {
                let rhs_type = self.infer_rhs_type_coercable_to(right.as_ref(), lhs_type.clone());
                (rhs_type, Ty::bool())
            }
            BinaryOperator::Arithmetic(arithmetic_op) => {
                let rhs_type_var = TyInfer::ty_var(None);
                let ret_ty = match self.lookup.find_arithmetic_binary_expr_output_type(
                    &lhs_type,
                    &rhs_type_var,
                    arithmetic_op,
                ) {
                    Some(it) => self.register(it),
                    None => Ty::unknown(),
                };
                let rhs_type = self.infer_rhs_type_coercable_to(right.as_ref(), rhs_type_var);
                (rhs_type, ret_ty)
            }
            BinaryOperator::Assignment(AssignmentOp::ArithmeticAssignment(_)) => {
                let rhs_type_var = TyInfer::ty_var(None);
                self.enforce_overloaded_binop_types(&lhs_type, &rhs_type_var, op);
                let rhs_type = self.infer_rhs_type_coercable_to(right.as_ref(), rhs_type_var);

                let lhs_adjustment = Adjustment::borrow_reference(TyReference::new(
                    lhs_type.clone(),
                    Mutability::Mutable,
                ));
                self.ctx
                    .apply_adjustment(&any_element(&left), lhs_adjustment);

                (rhs_type, Ty::unit())
            }
            BinaryOperator::Assignment(AssignmentOp::Eq) => {
                let rhs_type = match &right {
                    Some(right) => self.infer_type_coercable_to(right, lhs_type.clone()),
                    None => Ty::unknown(),
                };
                (rhs_type, Ty::unit())
            }
        };

        if op != BinaryOperator::Assignment(AssignmentOp::Eq)
            && self.is_builtin_binop(&lhs_type, &rhs_type, op)
        {
            let builtin_ret_ty = self.enforce_builtin_binop_types(&lhs_type, &rhs_type, op);
            if !matches!(
                op,
                BinaryOperator::Assignment(AssignmentOp::ArithmeticAssignment(_))
            ) {
                let _ = self.ctx.combine_types(&builtin_ret_ty, &ret_ty);
            }
        }

        ret_ty
    }

    /// The type of the right operand coerced to `expected`, with type variables resolved.
    fn infer_rhs_type_coercable_to(&mut self, right: Option<&PsiNode<RsExpr>>, expected: Ty) -> Ty {
        let rhs_type = match right {
            Some(right) => self.infer_type_coercable_to(right, expected),
            None => Ty::unknown(),
        };
        self.resolve_type_vars_with_obligations(&rhs_type)
    }

    /// `op` is an overloadable operator.
    fn enforce_overloaded_binop_types(&self, lhs_type: &Ty, rhs_type: &Ty, op: BinaryOperator) {
        if let Some(obligation) = self.select_overloaded_op(lhs_type, rhs_type, op) {
            self.ctx
                .fulfill
                .register_predicate_obligation(self.ctx, obligation);
        }
    }

    /// `op` is an overloadable operator.
    fn select_overloaded_op(
        &self,
        lhs_type: &Ty,
        rhs_type: &Ty,
        op: BinaryOperator,
    ) -> Option<Obligation> {
        let db = self.db();
        let trait_ = overloadable_operator(op)?.find_trait(db, self.items())?;
        let trait_ref = TraitRef::new(
            lhs_type.clone(),
            trait_.with_subst(db, std::slice::from_ref(rhs_type)),
        );
        Some(Obligation::from_predicate(Predicate::trait_(trait_ref)))
    }

    fn is_builtin_binop(&self, lhs_type: &Ty, rhs_type: &Ty, op: BinaryOperator) -> bool {
        match op.category() {
            Some(BinOpCategory::Shortcircuit) => true,
            Some(BinOpCategory::Shift) => lhs_type.is_integral() && rhs_type.is_integral(),
            Some(BinOpCategory::Math) => {
                lhs_type.is_integral() && rhs_type.is_integral()
                    || lhs_type.is_float() && rhs_type.is_float()
            }
            Some(BinOpCategory::Bitwise) => {
                lhs_type.is_integral() && rhs_type.is_integral()
                    || lhs_type.is_float() && rhs_type.is_float()
                    || matches!(lhs_type.kind(), TyKind::Bool(_))
                        && matches!(rhs_type.kind(), TyKind::Bool(_))
            }
            Some(BinOpCategory::Comparison) => lhs_type.is_scalar() && rhs_type.is_scalar(),
            None => false,
        }
    }

    fn enforce_builtin_binop_types(&self, lhs_type: &Ty, rhs_type: &Ty, op: BinaryOperator) -> Ty {
        match op.category() {
            Some(BinOpCategory::Shortcircuit) => {
                let _ = self.ctx.combine_types(lhs_type, &Ty::bool());
                Ty::bool()
            }
            Some(BinOpCategory::Shift) => lhs_type.clone(),
            Some(BinOpCategory::Math | BinOpCategory::Bitwise) => {
                let _ = self.ctx.combine_types(lhs_type, rhs_type);
                lhs_type.clone()
            }
            Some(BinOpCategory::Comparison) => {
                let _ = self.ctx.combine_types(lhs_type, rhs_type);
                Ty::bool()
            }
            None => Ty::unknown(),
        }
    }

    pub(super) fn infer_range_type(&mut self, expr: &PsiNode<RsRangeExpr>) -> Ty {
        let db = self.db();
        let exprs = expr.expr_list(db);
        let syntax = expr.syntax_node(db);
        let dot2 = syntax.dotdot();
        let dot3 = syntax.dotdotdot().or_else(|| syntax.dotdoteq());

        let (range_name, index_type) = if let Some(dot2) = dot2 {
            match exprs.as_slice() {
                [] => ("RangeFull", None),
                [e] => {
                    let range_name = if e.text_range().start() < dot2.text_range().start() {
                        "RangeFrom"
                    } else {
                        "RangeTo"
                    };
                    (range_name, Some(self.infer_type(e)))
                }
                [e1, e2] => {
                    let ty1 = self.infer_type(e1);
                    let ty2 = self.infer_type(e2);
                    ("Range", Some(self.get_more_complete_type_pair(ty1, ty2)))
                }
                _ => return Ty::unknown(),
            }
        } else if let Some(dot3) = dot3 {
            match exprs.as_slice() {
                [e] => {
                    if e.text_range().start() < dot3.text_range().start() {
                        return Ty::unknown();
                    }
                    ("RangeToInclusive", Some(self.infer_type(e)))
                }
                [e1, e2] => {
                    let ty1 = self.infer_type(e1);
                    let ty2 = self.infer_type(e2);
                    (
                        "RangeInclusive",
                        Some(self.get_more_complete_type_pair(ty1, ty2)),
                    )
                }
                _ => return Ty::unknown(),
            }
        } else {
            return Ty::unknown();
        };

        find_range_ty(db, self.items(), range_name, index_type)
    }

    pub(super) fn infer_index_expr_type(&mut self, expr: &PsiNode<RsIndexExpr>) -> Ty {
        let db = self.db();
        let lookup = self.lookup;
        let items = self.items();
        let container_expr = expr.container_expr(db);
        let Some(index_expr) = expr.index_expr(db) else {
            return Ty::unknown();
        };

        let container_type = self.infer_type(&container_expr);
        let index_type = self.infer_type(&index_expr);
        let index_type = self.ctx.resolve_type_vars_if_possible(&index_type);

        let mut autoderef = lookup.coercion_sequence(container_type.clone());
        let mut output = None;
        for ty in autoderef.by_ref() {
            if let Some(it) = lookup.find_index_output_type(&ty, &index_type) {
                output = Some(it);
                break;
            }
        }
        let Some(output) = output else {
            return Ty::unknown();
        };
        let result = self.register(output);
        if result.is_unknown() {
            return Ty::unknown();
        }

        self.ctx
            .fulfill
            .register_predicate_obligations(self.ctx, autoderef.obligations());

        let steps = autoderef.steps();
        let last_step = steps.last();
        let adjusted_ty = last_step.map_or(container_type, |it| it.to.clone());
        let mut adjustments = steps.to_adjustments(db, items);
        if !is_builtin_index(
            &adjusted_ty,
            &self.ctx.resolve_type_vars_if_possible(&index_type),
        ) {
            adjustments.push(Adjustment::borrow_reference(TyReference::new(
                adjusted_ty,
                Mutability::Immutable,
            )));
            if let Some(last_step) =
                last_step.filter(|it| it.get_kind(db, items) == AutoderefKind::ArrayToSlice)
            {
                adjustments.push(Adjustment::unsize(Ty::from(TyReference::new(
                    last_step.to.clone(),
                    Mutability::Immutable,
                ))));
            }
            self.ctx.write_overloaded_operator(&as_expr(expr));
        }
        self.ctx
            .apply_adjustments(&any_element(&container_expr), adjustments);
        result
    }

    pub(super) fn infer_array_type(
        &mut self,
        expr: &PsiNode<RsArrayExpr>,
        expected: Expectation,
    ) -> Ty {
        let db = self.db();
        let expected_elem_ty = expected
            .ty_as_nullable(self.ctx)
            .and_then(|ty| match ty.kind() {
                TyKind::Array(array) => Some(array.base.clone()),
                TyKind::Slice(slice) => Some(slice.element_type.clone()),
                _ => None,
            });
        let (element_type, size) = if expr.syntax_node(db).semicolon().is_some() {
            // It is "repeat expr", e.g. `[1; 5]`
            let element_type = match (expr.initializer(db), &expected_elem_ty) {
                (Some(initializer), Some(expected_elem_ty)) => {
                    self.infer_type_coercable_to(&initializer, expected_elem_ty.clone())
                }
                (Some(initializer), None) => self.infer_type(&initializer),
                (None, _) => return Ty::from(TySlice::new(Ty::unknown())),
            };
            let size_expr = expr.size_expr(db);
            let usize = Ty::integer(TyInteger::USize);
            let size = match size_expr {
                Some(size_expr) => {
                    self.infer_expr_type_expected_ty(&size_expr, Some(usize.clone()));
                    let resolver = PathExprResolver::from_context(self.ctx);
                    size_expr.evaluate(db, &usize, Some(&resolver))
                }
                None => Const::unknown(),
            };
            (element_type, size)
        } else {
            let element_types: Option<Vec<Ty>> = expr.array_elements(db).map(|elements| {
                elements
                    .iter()
                    .map(|it| {
                        self.infer_expr_type(
                            it,
                            Expectation::maybe_has_type(expected_elem_ty.clone()),
                            Needs::None,
                        )
                    })
                    .collect()
            });
            let size = match &element_types {
                Some(element_types) => usize_const(element_types.len()),
                None => Const::unknown(),
            };
            let element_types = element_types.unwrap_or_default();
            if element_types.is_empty() {
                return Ty::from(TyArray::new(
                    TyInfer::ty_var(None),
                    size.fold_ct_const_parameter_with(|it| {
                        Const::from(CtInferVar::new(Some(Const::from(it.clone()))))
                    }),
                ));
            }

            let element_type = self.get_more_complete_type(&element_types);
            let inferred_ty = match expected_elem_ty {
                Some(expected_elem_ty)
                    if self
                        .ctx
                        .try_coerce(self.lookup, &element_type, &expected_elem_ty)
                        .is_ok() =>
                {
                    expected_elem_ty
                }
                _ => element_type,
            };
            (inferred_ty, size)
        };

        Ty::from(TyArray::new(element_type, size))
    }
}

pub fn is_builtin_index(base_type: &Ty, index_type: &Ty) -> bool {
    matches!(base_type.kind(), TyKind::Array(_) | TyKind::Slice(_))
        && matches!(index_type.kind(), TyKind::Integer(TyInteger::USize, _))
}

/// Fresh inference variables for the type and const parameters of `declaration`.
fn fresh_generics(db: &RoverDb, declaration: &AnyRsGenericDeclaration) -> Substitution {
    let type_subst = declaration
        .generics(db)
        .into_iter()
        .map(|it| {
            let var = TyInfer::ty_var(Some(Ty::from(it.clone())));
            (it, var)
        })
        .collect();
    let const_subst = declaration
        .const_generics(db)
        .into_iter()
        .map(|it| {
            let var = Const::from(CtInferVar::new(Some(Const::from(it.clone()))));
            (it, var)
        })
        .collect();
    Substitution::new(type_subst, FxIndexMap::default(), const_subst)
}

/// The fields of `literal` that their own `#[cfg()]` attributes do not disable, and those they
/// disable.
fn struct_literal_fields(
    db: &RoverDb,
    literal: &PsiNode<RsStructLiteral>,
) -> (
    Vec<PsiNode<RsStructLiteralField>>,
    Vec<PsiNode<RsStructLiteralField>>,
) {
    let fields = literal
        .syntax_node(db)
        .struct_literal_body()
        .into_iter()
        .flat_map(|body| body.struct_literal_field_list().map(PsiNode::new));
    let (enabled, disabled) = partition_by_cfg(db, fields);
    (enabled.into_iter().map(|it| it.element).collect(), disabled)
}

/// The overloadable operator `op` is, if it is one.
pub(super) fn overloadable_operator(op: BinaryOperator) -> Option<AnyOverloadableBinaryOperator> {
    Some(match op {
        BinaryOperator::Arithmetic(op) => AnyOverloadableBinaryOperator::Arithmetic(op),
        BinaryOperator::Bool(BoolOp::Equality(op)) => AnyOverloadableBinaryOperator::Equality(op),
        BinaryOperator::Bool(BoolOp::Comparison(op)) => {
            AnyOverloadableBinaryOperator::Comparison(op)
        }
        BinaryOperator::Assignment(AssignmentOp::ArithmeticAssignment(op)) => {
            AnyOverloadableBinaryOperator::ArithmeticAssignment(op)
        }
        BinaryOperator::Bool(BoolOp::Logic(_)) | BinaryOperator::Assignment(AssignmentOp::Eq) => {
            return None;
        }
    })
}
