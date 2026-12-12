//! Lowering of expressions into places, temporaries and fake borrows.

use super::*;

#[allow(clippy::wrong_self_convention)]
impl<'db> MirBuilder<'db> {
    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/into.rs#L18
    pub(super) fn expr_into_place(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        place: &MirPlace,
    ) -> MirBuildResult<BlockAnd<()>> {
        check_canceled_current();
        let source = self.source_info(&expr.span);
        match &expr.kind {
            ThirExprKind::Unary { .. }
            | ThirExprKind::Binary { .. }
            | ThirExprKind::Box
            | ThirExprKind::Cast { .. }
            | ThirExprKind::Pointer
            | ThirExprKind::Repeat { .. }
            | ThirExprKind::Array { .. }
            | ThirExprKind::Tuple { .. }
            | ThirExprKind::Closure
            | ThirExprKind::ConstBlock { .. }
            | ThirExprKind::Literal { .. }
            | ThirExprKind::NamedConst { .. }
            | ThirExprKind::NonHirLiteral
            | ThirExprKind::ZstLiteral
            | ThirExprKind::ConstParam
            | ThirExprKind::ThreadLocalRef
            | ThirExprKind::StaticRef
            | ThirExprKind::OffsetOf => {
                let BlockAnd {
                    block,
                    elem: rvalue,
                } = self.to_local_rvalue(block, expr)?;
                Ok(block.push_assign(place.clone(), rvalue, source).and_unit())
            }
            ThirExprKind::Scope { region_scope, expr } => self
                .in_scope(Some(region_scope), |this| {
                    this.expr_into_place(block, expr, place)
                }),
            ThirExprKind::Block { block: ast_block } => {
                self.ast_block_into_place(block, ast_block, place, &expr.span)
            }
            ThirExprKind::Logical { op, left, right } => {
                let shortcircuit_block = self.basic_blocks.new(false);
                let else_block = self.basic_blocks.new(false);
                let join_block = self.basic_blocks.new(false);
                let BlockAnd { block, elem } = self.to_local_operand(block, left)?;
                match op {
                    LogicOp::And => block.terminate_with_if(
                        elem,
                        else_block.clone(),
                        shortcircuit_block.clone(),
                        Some(source.clone()),
                    ),
                    LogicOp::Or => block.terminate_with_if(
                        elem,
                        shortcircuit_block.clone(),
                        else_block.clone(),
                        Some(source.clone()),
                    ),
                }
                let shortcircuit_value = match op {
                    LogicOp::And => self.to_constant_boolean(false, &Ty::bool(), &expr.span),
                    LogicOp::Or => self.to_constant_boolean(true, &Ty::bool(), &expr.span),
                };
                shortcircuit_block.push_assign(
                    place.clone(),
                    MirRvalue::Use(MirOperand::Constant(shortcircuit_value)),
                    source.clone(),
                );
                shortcircuit_block.terminate_with_goto(join_block.clone(), Some(source.clone()));
                let right = self.to_local_operand(else_block, right)?;
                right
                    .block
                    .push_assign(place.clone(), MirRvalue::Use(right.elem), source.clone())
                    .terminate_with_goto(join_block.clone(), Some(source));
                Ok(join_block.and_unit())
            }
            ThirExprKind::If {
                if_then_scope,
                cond,
                then,
                else_,
            } => {
                let condition_scope = self.local_scope();

                let BlockAnd {
                    block: then_block,
                    elem: else_block,
                } = self.in_scope(Some(if_then_scope), |this| {
                    let source_info = if Self::is_let(cond) {
                        let variable_scope = this.source_scopes.new_source_scope(then.span.clone());
                        this.source_scopes.source_scope = variable_scope.clone();
                        MirSourceInfo::new(then.span.clone(), variable_scope)
                    } else {
                        this.source_info(&then.span)
                    };

                    this.in_if_then_scope(&condition_scope, &then.span, |this| {
                        let block = this
                            .then_else_break(
                                block,
                                cond,
                                Some(&condition_scope),
                                &condition_scope,
                                &source_info,
                            )?
                            .block;
                        this.expr_into_place(block, then, place)
                    })
                })?;

                let else_block = match else_ {
                    Some(else_) => self.expr_into_place(else_block, else_, place)?.block,
                    None => {
                        let source = self.source_info(&expr.span.end());
                        self.push_assign_unit(&else_block, place, &source);
                        else_block
                    }
                };

                let join_block = self.basic_blocks.new(false);
                then_block.terminate_with_goto(join_block.clone(), Some(source.clone()));
                else_block.terminate_with_goto(join_block.clone(), Some(source));

                Ok(join_block.and_unit())
            }
            ThirExprKind::Loop { body } => {
                let loop_block = self.basic_blocks.new(false);
                block.terminate_with_goto(loop_block.clone(), Some(source.clone()));
                self.in_breakable_scope(Some(loop_block.clone()), place, &expr.span, |this| {
                    let body_block = this.basic_blocks.new(false);
                    loop_block.terminate_with_false_unwind(
                        body_block.clone(),
                        None,
                        Some(source.clone()),
                    );
                    this.diverge_from(&loop_block);
                    let unit_temp = this.unit_temp();
                    let body_block_end = this.expr_into_place(body_block, body, &unit_temp)?;
                    body_block_end
                        .block
                        .terminate_with_goto(loop_block, Some(source));
                    Ok(None)
                })
            }
            ThirExprKind::Call {
                callee,
                args,
                from_call,
                ..
            } => {
                let BlockAnd {
                    mut block,
                    elem: callee,
                } = self.to_local_operand(block, callee)?;
                let mut operands = Vec::with_capacity(args.len());
                for arg in args {
                    let operand = self.to_local_call_operand(block, arg)?;
                    block = operand.block;
                    operands.push(operand.elem);
                }
                let success = self.basic_blocks.new(false);
                let target = (!expr.ty.is_never()).then(|| success.clone());
                block.terminate_with_call(
                    callee,
                    operands,
                    place.clone(),
                    target,
                    None,
                    *from_call,
                    Some(source),
                );
                self.diverge_from(&block);
                Ok(success.and_unit())
            }
            ThirExprKind::NeverToAny { span_expr } => {
                let topmost = self.scopes.topmost();
                let block = self
                    .to_temp(block, span_expr, Some(&topmost), Mutability::Mutable)?
                    .block;
                block.terminate_with_unreachable(Some(source));
                Ok(self.basic_blocks.new(false).and_unit())
            }
            ThirExprKind::Continue { .. }
            | ThirExprKind::Break { .. }
            | ThirExprKind::Return { .. } => self.statement_expr(block, expr, None),
            ThirExprKind::VarRef { .. }
            | ThirExprKind::UpvarRef
            | ThirExprKind::PlaceTypeAscription
            | ThirExprKind::ValueTypeAscription
            | ThirExprKind::Index { .. }
            | ThirExprKind::Deref { .. }
            | ThirExprKind::Field { .. } => {
                let BlockAnd {
                    block,
                    elem: source_place,
                } = self.to_place(block, expr)?;
                let operand = self.consume_by_copy_or_move(source_place);
                block.push_assign(place.clone(), MirRvalue::Use(operand), source);
                Ok(block.and_unit())
            }
            ThirExprKind::Assign { .. } | ThirExprKind::AssignOp { .. } => {
                let block = self.statement_expr(block, expr, None)?.block;
                self.push_assign_unit(&block, place, &source);
                Ok(block.and_unit())
            }
            ThirExprKind::Adt {
                definition,
                variant_index,
                fields,
                base,
            } => {
                // First process the set of fields that were provided, evaluating them in the
                // order given by the user.
                let mut block = block;
                let mut fields_map = FxHashMap::default();
                for field in fields {
                    let topmost = self.scopes.topmost();
                    let operand =
                        self.to_operand(block, &field.expr, Some(&topmost), NeedsTemporary::Maybe)?;
                    block = operand.block;
                    fields_map.insert(field.name, operand.elem);
                }

                if base.is_some() {
                    return Err(MirBuildError::NotImplemented(
                        "functional record update syntax",
                    ));
                }
                let field_count = definition
                    .variant(self.db, *variant_index)
                    .fields(self.db)
                    .len();
                let operands = (0..field_count)
                    .map(|index| {
                        fields_map.remove(&index).ok_or_else(|| {
                            illegal_state("Mismatched fields in struct literal and definition")
                        })
                    })
                    .collect::<MirBuildResult<Vec<_>>>()?;

                let rvalue = MirRvalue::Aggregate {
                    operands,
                    kind: AggregateKind::Adt {
                        definition: definition.clone(),
                        variant_index: *variant_index,
                        ty: expr.ty.clone(),
                    },
                };
                Ok(block.push_assign(place.clone(), rvalue, source).and_unit())
            }
            ThirExprKind::Use { source: inner } => self.expr_into_place(block, inner, place),
            ThirExprKind::Borrow { kind, arg } => {
                let BlockAnd {
                    block,
                    elem: arg_place,
                } = match kind {
                    MirBorrowKind::Shared => self.to_read_only_place(block, arg)?,
                    _ => self.to_place(block, arg)?,
                };
                let borrow = MirRvalue::Ref {
                    borrow_kind: *kind,
                    place: arg_place,
                };
                block.push_assign(place.clone(), borrow, source);
                Ok(block.and_unit())
            }
            ThirExprKind::Match {
                expr: scrutinee,
                arms,
            } => self.match_expr(block, place, &expr.span, scrutinee, arms),
            ThirExprKind::Let {
                pat,
                expr: scrutinee,
            } => {
                let scope = self.local_scope();
                let BlockAnd {
                    block: true_block,
                    elem: false_block,
                } = self.in_if_then_scope(&scope, &expr.span, |this| {
                    this.lower_let_expr(block, scrutinee, pat, &scope, None, &expr.span, true)
                })?;

                let true_constant = MirConstant::value(
                    MirConstValue::Scalar(MirScalar::from_boolean(true)),
                    Ty::bool(),
                    expr.span.clone(),
                );
                true_block.push_assign_constant(place.clone(), true_constant, source.clone());

                let false_constant = MirConstant::value(
                    MirConstValue::Scalar(MirScalar::from_boolean(false)),
                    Ty::bool(),
                    expr.span.clone(),
                );
                false_block.push_assign_constant(place.clone(), false_constant, source.clone());

                let join_block = self.basic_blocks.new(false);
                true_block.terminate_with_goto(join_block.clone(), Some(source.clone()));
                false_block.terminate_with_goto(join_block.clone(), Some(source));
                Ok(join_block.and_unit())
            }
            ThirExprKind::AddressOf => Err(MirBuildError::NotImplemented("raw borrows")),
            ThirExprKind::InlineAsm => Err(MirBuildError::NotImplemented("inline assembly")),
            ThirExprKind::Yield => Err(MirBuildError::NotImplemented("yield expressions")),
        }
    }

    /// Adds a new temporary value of type `ty`.
    ///
    /// No cleanup is scheduled for this temporary: call `schedule_drop` once it is initialized.
    pub fn temp(&mut self, ty: &Ty, span: &MirSpan) -> MirPlace {
        let source = self.outermost_source_info(span);
        let temp =
            self.local_decls
                .new_local(Mutability::Mutable, true, None, None, ty.clone(), source);
        MirPlace::new(temp, Vec::new())
    }

    pub(super) fn consume_by_copy_or_move(&self, place: MirPlace) -> MirOperand {
        if place.ty(self.db).ty.is_moves_by_default(&self.impl_lookup) {
            MirOperand::Move(place)
        } else {
            MirOperand::Copy(place)
        }
    }

    fn to_read_only_place(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<MirPlace>> {
        Ok(self
            .to_read_only_place_builder(block, expr)?
            .map(|it| it.to_place()))
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/as_place.rs#L357
    pub(super) fn to_place(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<MirPlace>> {
        Ok(self.to_place_builder(block, expr)?.map(|it| it.to_place()))
    }

    fn to_read_only_place_builder(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<PlaceBuilder>> {
        self.expr_to_place(block, expr, Mutability::Immutable, None)
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/as_place.rs#L368
    pub(super) fn to_place_builder(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<PlaceBuilder>> {
        self.expr_to_place(block, expr, Mutability::Mutable, None)
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/as_place.rs#L404
    fn expr_to_place(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        mutability: Mutability,
        fake_borrow_temps: Option<&mut Vec<MirLocal>>,
    ) -> MirBuildResult<BlockAnd<PlaceBuilder>> {
        let source_info = self.source_info(&expr.span);
        match &expr.kind {
            ThirExprKind::Scope {
                region_scope,
                expr: inner,
            } => self.in_scope(Some(region_scope), |this| {
                this.expr_to_place(block, inner, mutability, fake_borrow_temps)
            }),
            ThirExprKind::Field {
                expr: inner,
                field_index,
            } => {
                let place_builder =
                    self.expr_to_place(block, inner, mutability, fake_borrow_temps)?;
                if let TyKind::Adt(adt) = inner.ty.kind()
                    && let AnyRsStructOrEnumItemElement::EnumItem(_) = adt.item
                {
                    return Err(MirBuildError::NotImplemented(
                        "field access of an enum variant",
                    ));
                }
                Ok(place_builder.map(|it| it.field(*field_index, expr.ty.clone())))
            }
            ThirExprKind::Deref { arg } => Ok(self
                .expr_to_place(block, arg, mutability, fake_borrow_temps)?
                .map(PlaceBuilder::deref)),
            ThirExprKind::Index { lhs, index } => self.lower_index_expression(
                block,
                lhs,
                index,
                mutability,
                fake_borrow_temps,
                expr.temp_lifetime.as_ref(),
                &expr.span,
                &source_info,
            ),
            ThirExprKind::UpvarRef => Err(MirBuildError::NotImplemented("upvar references")),
            ThirExprKind::VarRef { local } => {
                let local = self.var_local(local)?;
                Ok(block.and(PlaceBuilder::new(local)))
            }
            ThirExprKind::PlaceTypeAscription => {
                Err(MirBuildError::NotImplemented("place type ascriptions"))
            }
            ThirExprKind::ValueTypeAscription => {
                Err(MirBuildError::NotImplemented("value type ascriptions"))
            }
            ThirExprKind::Array { .. }
            | ThirExprKind::Tuple { .. }
            | ThirExprKind::Cast { .. }
            | ThirExprKind::Adt { .. }
            | ThirExprKind::Closure
            | ThirExprKind::Unary { .. }
            | ThirExprKind::Binary { .. }
            | ThirExprKind::Logical { .. }
            | ThirExprKind::Box
            | ThirExprKind::Use { .. }
            | ThirExprKind::NeverToAny { .. }
            | ThirExprKind::Pointer
            | ThirExprKind::Repeat { .. }
            | ThirExprKind::Borrow { .. }
            | ThirExprKind::AddressOf
            | ThirExprKind::Match { .. }
            | ThirExprKind::If { .. }
            | ThirExprKind::Loop { .. }
            | ThirExprKind::Block { .. }
            | ThirExprKind::Let { .. }
            | ThirExprKind::Assign { .. }
            | ThirExprKind::AssignOp { .. }
            | ThirExprKind::Break { .. }
            | ThirExprKind::Continue { .. }
            | ThirExprKind::Return { .. }
            | ThirExprKind::Literal { .. }
            | ThirExprKind::NamedConst { .. }
            | ThirExprKind::NonHirLiteral
            | ThirExprKind::ZstLiteral
            | ThirExprKind::ConstParam
            | ThirExprKind::ConstBlock { .. }
            | ThirExprKind::StaticRef
            | ThirExprKind::InlineAsm
            | ThirExprKind::OffsetOf
            | ThirExprKind::Yield
            | ThirExprKind::ThreadLocalRef
            | ThirExprKind::Call { .. } => Ok(self
                .to_temp(block, expr, expr.temp_lifetime.as_ref(), mutability)?
                .map(PlaceBuilder::new)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_index_expression(
        &mut self,
        block: MirBasicBlockImpl,
        base: &ThirExpr,
        index: &ThirExpr,
        mutability: Mutability,
        fake_borrow_temps: Option<&mut Vec<MirLocal>>,
        temp_lifetime: Option<&Scope>,
        span: &MirSpan,
        source_info: &MirSourceInfo,
    ) -> MirBuildResult<BlockAnd<PlaceBuilder>> {
        let is_outermost_index = fake_borrow_temps.is_none();
        let mut outermost_fake_borrow_temps = Vec::new();
        let fake_borrow_temps = match fake_borrow_temps {
            Some(temps) => temps,
            None => &mut outermost_fake_borrow_temps,
        };

        let BlockAnd {
            block,
            elem: base_place,
        } = self.expr_to_place(block, base, mutability, Some(&mut *fake_borrow_temps))?;

        // Making this a *fresh* temporary means we do not have to worry about the index changing
        // later: nothing will ever change this temporary. The "retagging" transformation (for
        // Stacked Borrows) relies on this.
        let BlockAnd { block, elem: idx } =
            self.to_temp(block, index, temp_lifetime, Mutability::Immutable)?;

        let mut block = self.bounds_check(block, &base_place, &idx, span, source_info);

        if is_outermost_index {
            block = self.read_fake_borrows(block, fake_borrow_temps, source_info);
        } else {
            self.add_fake_borrows_of_base(&base_place.to_place())?;
        }

        Ok(block.and(base_place.index(idx)))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn lower_let_expr(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        pat: &ThirPat,
        else_target: &Scope,
        source_scope: Option<&MirSourceScope>,
        _span: &MirSpan,
        declare_bindings: bool,
    ) -> MirBuildResult<BlockAnd<()>> {
        let BlockAnd {
            block,
            elem: expr_place_builder,
        } = self.lower_scrutinee(block, expr)?;
        let wildcard = ThirPat::new(ThirPatKind::Wild, pat.ty.clone(), MirSpan::Fake);
        let mut candidates = [
            MirCandidate::new(expr_place_builder.clone(), pat.clone(), false),
            MirCandidate::new(expr_place_builder.clone(), wildcard, false),
        ];
        self.lower_match_tree(block, &pat.source, &pat.source, false, &mut candidates)?;
        let [guard_candidate, otherwise_candidate] = &candidates;
        let expr_place = expr_place_builder.try_to_place();
        let otherwise_post_guard_block = otherwise_candidate
            .pre_binding_block
            .clone()
            .ok_or_else(|| illegal_state("The otherwise candidate of a let has no block"))?;
        let else_source = self.source_info(&expr.span);
        self.break_for_else(&otherwise_post_guard_block, else_target, &else_source)?;

        if declare_bindings {
            self.declare_bindings(
                source_scope.cloned(),
                &pat.source,
                pat,
                None,
                Some((expr_place, expr.span.clone())),
            )?;
        }

        let outer_source_info = self.source_info(&pat.source);
        let post_guard_block =
            self.bind_pattern(&outer_source_info, guard_candidate, &expr.span, None, false)?;
        Ok(post_guard_block.and_unit())
    }

    fn bounds_check(
        &mut self,
        block: MirBasicBlockImpl,
        slice: &PlaceBuilder,
        index: &MirLocal,
        span: &MirSpan,
        source_info: &MirSourceInfo,
    ) -> MirBasicBlockImpl {
        let len = self
            .local_decls
            .new_local(
                Mutability::Mutable,
                false,
                None,
                None,
                Ty::integer(TyInteger::USize),
                self.outermost_source_info(span),
            )
            .into_place();
        let lt = self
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
        let index_place = MirPlace::new(index.clone(), Vec::new());

        // len = len(slice)
        let block = block.push_assign(
            len.clone(),
            MirRvalue::Len(slice.to_place()),
            source_info.clone(),
        );
        // lt = idx < len
        let block = block.push_assign(
            lt.clone(),
            MirRvalue::BinaryOpUse {
                op: MirBinaryOperator::Comparison(ComparisonOp::Lt),
                left: MirOperand::Copy(index_place.clone()),
                right: MirOperand::Copy(len.clone()),
            },
            source_info.clone(),
        );

        let msg = MirAssertKind::BoundsCheck {
            len: MirOperand::Move(len),
            index: MirOperand::Copy(index_place),
        };
        self.assert(&block, MirOperand::Move(lt), true, span, msg)
    }

    fn add_fake_borrows_of_base(&self, base_place: &MirPlace) -> MirBuildResult<()> {
        let place_ty = base_place.ty(self.db);
        if let TyKind::Slice(_) = place_ty.ty.kind() {
            // We need to create fake borrows to ensure that the bounds check that we just did
            // stays valid. Since we can't assign to unsized values, we only need to ensure that
            // none of the pointers in the base place are modified.
            for (idx, elem) in base_place.projections.iter().enumerate().rev() {
                match elem {
                    MirProjectionElem::Deref => {}
                    MirProjectionElem::Index(_) => {
                        let index_ty = MirPlace::ty_from(
                            self.db,
                            &base_place.local,
                            &base_place.projections[..idx],
                        );
                        match index_ty.ty.kind() {
                            // The previous index expression has already done any index
                            // expressions needed here.
                            TyKind::Slice(_) => break,
                            TyKind::Array(_) => {}
                            _ => return Err(illegal_state("unexpected index base")),
                        }
                    }
                    MirProjectionElem::Field { .. }
                    | MirProjectionElem::Downcast { .. }
                    | MirProjectionElem::ConstantIndex { .. } => {}
                }
            }
        }
        Ok(())
    }

    fn read_fake_borrows(
        &mut self,
        block: MirBasicBlockImpl,
        fake_borrow_temps: &[MirLocal],
        source_info: &MirSourceInfo,
    ) -> MirBasicBlockImpl {
        // All indexes have been evaluated now, read all of the fake borrows so that they are
        // live across those index expressions.
        fake_borrow_temps.iter().fold(block, |block, temp| {
            block.push_fake_read(
                FakeReadCause::ForIndex,
                MirPlace::new(temp.clone(), Vec::new()),
                source_info.clone(),
            )
        })
    }
}
