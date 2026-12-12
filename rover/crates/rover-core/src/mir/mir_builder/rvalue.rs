//! Lowering of rvalues, operands, constants and checked arithmetic.

use super::*;

#[allow(clippy::wrong_self_convention)]
impl<'db> MirBuilder<'db> {
    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/as_rvalue.rs#L28
    pub(super) fn to_local_rvalue(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<MirRvalue>> {
        let scope = self.scopes.topmost();
        self.to_rvalue(block, expr, &scope)
    }

    pub(super) fn to_local_operand(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<MirOperand>> {
        let scope = self.scopes.topmost();
        self.to_operand(block, expr, Some(&scope), NeedsTemporary::Maybe)
    }

    pub(super) fn to_local_call_operand(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<MirOperand>> {
        let scope = self.scopes.topmost();
        self.to_call_operand(block, expr, &scope)
    }

    fn to_call_operand(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        scope: &Scope,
    ) -> MirBuildResult<BlockAnd<MirOperand>> {
        if let ThirExprKind::Scope {
            region_scope,
            expr: inner,
        } = &expr.kind
        {
            return self.in_scope(Some(region_scope), |this| {
                this.to_call_operand(block, inner, scope)
            });
        }
        self.to_operand(block, expr, Some(scope), NeedsTemporary::Maybe)
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/as_rvalue.rs#L38
    fn to_rvalue(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        scope: &Scope,
    ) -> MirBuildResult<BlockAnd<MirRvalue>> {
        match &expr.kind {
            ThirExprKind::Scope {
                region_scope,
                expr: inner,
            } => self.in_scope(Some(region_scope), |this| {
                this.to_rvalue(block, inner, scope)
            }),
            ThirExprKind::Literal { .. }
            | ThirExprKind::NamedConst { .. }
            | ThirExprKind::NonHirLiteral
            | ThirExprKind::ZstLiteral
            | ThirExprKind::ConstParam
            | ThirExprKind::ConstBlock { .. }
            | ThirExprKind::StaticRef => {
                let constant = self.to_constant_thir_expr(expr)?;
                Ok(block.and(MirRvalue::Use(MirOperand::Constant(constant))))
            }
            ThirExprKind::Unary { op, arg } => {
                let operand = self.to_operand(block, arg, Some(scope), NeedsTemporary::No)?;
                let source = self.source_info(&expr.span);
                let operand = self.assert_no_neg_overflow(operand, expr, &expr.ty, &source)?;
                Ok(operand.map(|operand| MirRvalue::UnaryOpUse { op: *op, operand }))
            }
            ThirExprKind::Binary { op, left, right } => {
                let left = self.to_operand(block, left, Some(scope), NeedsTemporary::Maybe)?;
                let right = self.to_operand(left.block, right, Some(scope), NeedsTemporary::No)?;
                let operands = right.block.and((left.elem, right.elem));
                self.build_binary_op(operands, op, &expr.ty, &expr.span)
            }
            ThirExprKind::Array { fields } => {
                let element_type = match expr.ty.kind() {
                    TyKind::Array(array) => array.base.clone(),
                    _ => Ty::unknown(),
                };
                let BlockAnd {
                    block,
                    elem: operands,
                } = self.to_operands(block, fields, scope)?;
                Ok(block.and(MirRvalue::Aggregate {
                    operands,
                    kind: AggregateKind::Array { ty: element_type },
                }))
            }
            ThirExprKind::Repeat { value, count } => {
                if count.as_long() == Some(0) {
                    let source = self.source_info(&expr.span);
                    self.build_zero_repeat(block, value, Some(scope), &source)
                } else {
                    let operand = self.to_operand(block, value, Some(scope), NeedsTemporary::No)?;
                    Ok(operand.map(|operand| MirRvalue::Repeat {
                        operand,
                        count: count.clone(),
                    }))
                }
            }
            ThirExprKind::Tuple { fields } => {
                let BlockAnd {
                    block,
                    elem: operands,
                } = self.to_operands(block, fields, scope)?;
                Ok(block.and(MirRvalue::Aggregate {
                    operands,
                    kind: AggregateKind::Tuple,
                }))
            }
            ThirExprKind::Assign { .. } | ThirExprKind::AssignOp { .. } => {
                let block = self.statement_expr(block, expr, None)?.block;
                let unit = MirConstant::zero_sized(Ty::unit(), expr.span.clone());
                Ok(block.and(MirRvalue::Use(MirOperand::Constant(unit))))
            }
            ThirExprKind::Cast { source } => {
                let operand = self.to_operand(block, source, Some(scope), NeedsTemporary::No)?;
                let from_ty = MirCastTy::from(&source.ty);
                let cast_ty = MirCastTy::from(&expr.ty);
                let rvalue = MirRvalue::create_cast(
                    from_ty.as_ref(),
                    cast_ty.as_ref(),
                    operand.elem,
                    expr.ty.clone(),
                )?;
                Ok(operand.block.and(rvalue))
            }
            ThirExprKind::Yield
            | ThirExprKind::Block { .. }
            | ThirExprKind::Match { .. }
            | ThirExprKind::If { .. }
            | ThirExprKind::NeverToAny { .. }
            | ThirExprKind::Use { .. }
            | ThirExprKind::Borrow { .. }
            | ThirExprKind::AddressOf
            | ThirExprKind::Adt { .. }
            | ThirExprKind::Loop { .. }
            | ThirExprKind::Logical { .. }
            | ThirExprKind::Call { .. }
            | ThirExprKind::Field { .. }
            | ThirExprKind::Let { .. }
            | ThirExprKind::Deref { .. }
            | ThirExprKind::Index { .. }
            | ThirExprKind::VarRef { .. }
            | ThirExprKind::UpvarRef
            | ThirExprKind::Break { .. }
            | ThirExprKind::Continue { .. }
            | ThirExprKind::Return { .. }
            | ThirExprKind::InlineAsm
            | ThirExprKind::PlaceTypeAscription
            | ThirExprKind::ValueTypeAscription => Ok(self
                .to_operand(block, expr, Some(scope), NeedsTemporary::No)?
                .map(MirRvalue::Use)),
            ThirExprKind::Box => Err(MirBuildError::NotImplemented("box expressions")),
            ThirExprKind::Pointer => Err(MirBuildError::NotImplemented("pointer coercions")),
            ThirExprKind::Closure => Err(MirBuildError::NotImplemented("closures")),
            ThirExprKind::ThreadLocalRef => {
                Err(MirBuildError::NotImplemented("thread local references"))
            }
            ThirExprKind::OffsetOf => Err(MirBuildError::NotImplemented("offset_of")),
        }
    }

    /// Evaluates `exprs` into operands in order, for the fields of an aggregate.
    fn to_operands(
        &mut self,
        block: MirBasicBlockImpl,
        exprs: &[ThirExpr],
        scope: &Scope,
    ) -> MirBuildResult<BlockAnd<Vec<MirOperand>>> {
        let mut block = block;
        let mut operands = Vec::with_capacity(exprs.len());
        for expr in exprs {
            let operand = self.to_operand(block, expr, Some(scope), NeedsTemporary::Maybe)?;
            block = operand.block;
            operands.push(operand.elem);
        }
        Ok(block.and(operands))
    }

    fn build_zero_repeat(
        &mut self,
        block: MirBasicBlockImpl,
        value: &ThirExpr,
        scope: Option<&Scope>,
        outer_source_info: &MirSourceInfo,
    ) -> MirBuildResult<BlockAnd<MirRvalue>> {
        let mut block = block;
        match &value.kind {
            ThirExprKind::ConstBlock { .. }
            | ThirExprKind::Literal { .. }
            | ThirExprKind::NonHirLiteral
            | ThirExprKind::ZstLiteral
            | ThirExprKind::ConstParam
            | ThirExprKind::StaticRef
            | ThirExprKind::NamedConst { .. } => {
                // Repeating a const does nothing.
            }
            _ => {
                // For a non-const, we may need to generate an appropriate `Drop`.
                let operand = self.to_operand(block, value, scope, NeedsTemporary::No)?;
                block = operand.block;
                if let MirOperand::Move(to_drop) = operand.elem {
                    let success = self.basic_blocks.new(false);
                    block.terminate_with_drop(
                        to_drop,
                        success.clone(),
                        None,
                        Some(outer_source_info.clone()),
                    );
                    self.diverge_from(&block);
                    block = success;
                }
            }
        }
        Ok(block.and(MirRvalue::Aggregate {
            operands: Vec::new(),
            kind: AggregateKind::Array {
                ty: value.ty.clone(),
            },
        }))
    }

    pub(super) fn build_binary_op(
        &mut self,
        block_and: BlockAnd<(MirOperand, MirOperand)>,
        op: &BinaryOperator,
        ty: &Ty,
        span: &MirSpan,
    ) -> MirBuildResult<BlockAnd<MirRvalue>> {
        let BlockAnd {
            block,
            elem: (left, right),
        } = block_and;
        let source = self.source_info(span);
        let mir_op = op
            .to_mir()
            .ok_or_else(|| illegal_state(format!("{op:?} cannot be a MIR operator")))?;

        if self.check_overflow
            && let BinaryOperator::Arithmetic(arithmetic_op) = *op
            && arithmetic_op.is_checkable()
            && ty.is_integral()
        {
            let result_ty = Ty::from(TyTuple::new(vec![ty.clone(), Ty::bool()]));
            let result_place = self
                .local_decls
                .new_local(
                    Mutability::Mutable,
                    false,
                    None,
                    None,
                    result_ty,
                    self.outermost_source_info(span),
                )
                .into_place();
            let value = result_place.make_field(0, ty.clone());
            let overflow = result_place.make_field(1, Ty::bool());
            let block = block.push_assign(
                result_place,
                MirRvalue::CheckedBinaryOpUse {
                    op: mir_op,
                    left: left.to_copy(),
                    right: right.to_copy(),
                },
                source,
            );
            let block = self.assert(
                &block,
                MirOperand::Move(overflow),
                false,
                span,
                MirAssertKind::Overflow {
                    op: arithmetic_op,
                    left,
                    right,
                },
            );
            return Ok(block.and(MirRvalue::Use(MirOperand::Move(value))));
        }

        let arithmetic_op = match *op {
            BinaryOperator::Arithmetic(op @ (ArithmeticOp::Div | ArithmeticOp::Rem))
                if ty.is_integral() =>
            {
                op
            }
            _ => {
                return Ok(block.and(MirRvalue::BinaryOpUse {
                    op: mir_op,
                    left,
                    right,
                }));
            }
        };

        let zero_assert = if arithmetic_op == ArithmeticOp::Div {
            MirAssertKind::DivisionByZero(left.to_copy())
        } else {
            MirAssertKind::ReminderByZero(left.to_copy())
        };
        let overflow_assert = MirAssertKind::Overflow {
            op: arithmetic_op,
            left: left.to_copy(),
            right: right.to_copy(),
        };

        let is_zero = self
            .local_decls
            .new_local(
                Mutability::Mutable,
                false,
                None,
                None,
                Ty::bool(),
                self.outermost_source_info(span),
            )
            .into_place();
        let zero = MirOperand::Constant(self.to_constant_long(0, ty, span));
        block.push_assign(
            is_zero.clone(),
            MirRvalue::BinaryOpUse {
                op: MirBinaryOperator::Equality(EqualityOp::Eq),
                left: right.to_copy(),
                right: zero,
            },
            source.clone(),
        );
        let block = self.assert(&block, MirOperand::Move(is_zero), false, span, zero_assert);
        let block_and = block.and((left.clone(), right.clone()));
        Ok(self
            .assert_div_overflow(block_and, ty, overflow_assert, &source)?
            .map(|()| MirRvalue::BinaryOpUse {
                op: mir_op,
                left,
                right,
            }))
    }

    fn assert_div_overflow(
        &mut self,
        block_and: BlockAnd<(MirOperand, MirOperand)>,
        ty: &Ty,
        assert: MirAssertKind,
        source: &MirSourceInfo,
    ) -> MirBuildResult<BlockAnd<()>> {
        if !ty.is_signed() {
            return Ok(block_and.map(|_| ()));
        }
        let BlockAnd {
            block,
            elem: (left, right),
        } = block_and;
        let TyKind::Integer(integer, _) = ty.kind() else {
            return Err(illegal_state(
                "Division overflow check of a non-integer type",
            ));
        };
        let neg_one = MirOperand::Constant(self.to_constant_long(-1, ty, &source.span));
        let min =
            MirOperand::Constant(self.to_constant_long(integer.min_value(), ty, &source.span));

        let is_neg_one = self.new_bool_local(source);
        let is_min = self.new_bool_local(source);
        let overflow = self.new_bool_local(source);

        let block = block
            .push_assign(
                is_neg_one.clone(),
                MirRvalue::BinaryOpUse {
                    op: MirBinaryOperator::Equality(EqualityOp::Eq),
                    left: right.to_copy(),
                    right: neg_one,
                },
                source.clone(),
            )
            .push_assign(
                is_min.clone(),
                MirRvalue::BinaryOpUse {
                    op: MirBinaryOperator::Equality(EqualityOp::Eq),
                    left: left.to_copy(),
                    right: min,
                },
                source.clone(),
            )
            .push_assign(
                overflow.clone(),
                MirRvalue::BinaryOpUse {
                    op: MirBinaryOperator::Arithmetic(ArithmeticOp::BitAnd),
                    left: MirOperand::Move(is_neg_one),
                    right: MirOperand::Move(is_min),
                },
                source.clone(),
            );
        let block = self.assert(
            &block,
            MirOperand::Move(overflow),
            false,
            &source.span,
            assert,
        );
        Ok(block.and_unit())
    }

    fn assert_no_neg_overflow(
        &mut self,
        block_and: BlockAnd<MirOperand>,
        kind: &ThirExpr,
        type_: &Ty,
        source: &MirSourceInfo,
    ) -> MirBuildResult<BlockAnd<MirOperand>> {
        let is_negation = matches!(
            kind.kind,
            ThirExprKind::Unary {
                op: UnaryOperator::Minus,
                ..
            }
        );
        let needs_assertion = self.check_overflow && is_negation && type_.is_signed();
        if !needs_assertion {
            return Ok(block_and);
        }
        let TyKind::Integer(integer, _) = type_.kind() else {
            return Err(illegal_state(
                "Negation overflow check of a non-integer type",
            ));
        };
        let BlockAnd {
            block,
            elem: operand,
        } = block_and;
        let is_min = self.new_bool_local(source);
        let min = self.to_constant_long(integer.min_value(), type_, &source.span);
        let eq = MirRvalue::BinaryOpUse {
            op: MirBinaryOperator::Equality(EqualityOp::Eq),
            left: operand.to_copy(),
            right: MirOperand::Constant(min),
        };
        let block = block.push_assign(is_min.clone(), eq, source.clone());
        let block = self.assert(
            &block,
            MirOperand::Move(is_min),
            false,
            &source.span,
            MirAssertKind::OverflowNeg(operand.to_copy()),
        );
        Ok(block.and(operand))
    }

    fn new_bool_local(&mut self, source: &MirSourceInfo) -> MirPlace {
        self.local_decls
            .new_local(
                Mutability::Mutable,
                false,
                None,
                None,
                Ty::bool(),
                source.clone(),
            )
            .into_place()
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/as_operand.rs#L100
    pub(super) fn to_operand(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        scope: Option<&Scope>,
        needs_temporary: NeedsTemporary,
    ) -> MirBuildResult<BlockAnd<MirOperand>> {
        if let ThirExprKind::Scope {
            region_scope,
            expr: inner,
        } = &expr.kind
        {
            return self.in_scope(Some(region_scope), |this| {
                this.to_operand(block, inner, scope, needs_temporary)
            });
        }

        match MirCategory::of(expr) {
            Some(MirCategory::Constant)
                if needs_temporary == NeedsTemporary::No || !expr.ty.needs_drop() =>
            {
                let constant = self.to_constant_thir_expr(expr)?;
                Ok(block.and(MirOperand::Constant(constant)))
            }
            Some(MirCategory::Constant | MirCategory::Place | MirCategory::Rvalue(_)) => Ok(self
                .to_temp(block, expr, scope, Mutability::Mutable)?
                .map(|local| MirOperand::Move(MirPlace::new(local, Vec::new())))),
            None => Err(illegal_state("An expression without a category")),
        }
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/as_temp.rs#L13
    pub(super) fn to_temp(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        temp_lifetime: Option<&Scope>,
        mutability: Mutability,
    ) -> MirBuildResult<BlockAnd<MirLocal>> {
        if let ThirExprKind::Scope {
            region_scope,
            expr: inner,
        } = &expr.kind
        {
            return self.in_scope(Some(region_scope), |this| {
                this.to_temp(block, inner, temp_lifetime, mutability)
            });
        }
        let source = self.outermost_source_info(&expr.span);
        let local_place = self
            .local_decls
            .new_local(mutability, false, None, None, expr.ty.clone(), source)
            .into_place();
        let local = local_place.local.clone();
        let source = self.source_info(&expr.span);
        match &expr.kind {
            ThirExprKind::Break { .. }
            | ThirExprKind::Continue { .. }
            | ThirExprKind::Return { .. } => {}
            ThirExprKind::Block { block: ast_block }
                if ast_block.expr.is_none() && expr.ty.is_never() => {}
            _ => {
                block.push_storage_live(local.clone(), source);
                if let Some(temp_lifetime) = temp_lifetime {
                    self.schedule_drop(temp_lifetime, &local, DropKind::Storage)?;
                }
            }
        }

        if let Some(temp_lifetime) = temp_lifetime {
            self.schedule_drop(temp_lifetime, &local, DropKind::Value)?;
        }

        Ok(self
            .expr_into_place(block, expr, &local_place)?
            .map(|()| local))
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/as_constant.rs#L20
    fn to_constant_thir_expr(&self, expr: &ThirExpr) -> MirBuildResult<MirConstant> {
        match &expr.kind {
            ThirExprKind::Literal { literal, neg } => {
                if let Some(value) = literal.integer_value(self.db)
                    && expr.ty.is_integral()
                {
                    let value = if *neg { value.wrapping_neg() } else { value };
                    Ok(self.to_constant_long(value, &expr.ty, &expr.span))
                } else if let Some(value) = literal.boolean_value(self.db)
                    && let TyKind::Bool(_) = expr.ty.kind()
                {
                    Ok(self.to_constant_boolean(value, &expr.ty, &expr.span))
                } else {
                    Err(MirBuildError::NotImplemented(
                        "constants of this literal kind",
                    ))
                }
            }
            ThirExprKind::NonHirLiteral => {
                Err(MirBuildError::NotImplemented("non-HIR literal constants"))
            }
            ThirExprKind::ZstLiteral => {
                Ok(MirConstant::zero_sized(expr.ty.clone(), expr.span.clone()))
            }
            ThirExprKind::NamedConst { def } => Ok(MirConstant::unevaluated(
                def.clone(),
                expr.ty.clone(),
                expr.span.clone(),
            )),
            ThirExprKind::ConstParam => {
                Err(MirBuildError::NotImplemented("const parameter constants"))
            }
            ThirExprKind::ConstBlock { block } => Ok(MirConstant::inline_const(
                block.clone(),
                expr.ty.clone(),
                expr.span.clone(),
            )),
            ThirExprKind::StaticRef => Err(MirBuildError::NotImplemented("static references")),
            _ => Err(illegal_state(format!(
                "expression is not a valid constant: {expr:?}"
            ))),
        }
    }

    pub(super) fn to_constant_boolean(&self, bool: bool, ty: &Ty, source: &MirSpan) -> MirConstant {
        self.to_constant_long(i64::from(bool), ty, source)
    }

    fn to_constant_long(&self, value: i64, ty: &Ty, source: &MirSpan) -> MirConstant {
        MirConstant::value(
            MirConstValue::Scalar(MirScalar::Int(MirScalarInt::new(value, 0))),
            ty.clone(),
            source.clone(),
        )
    }
}
