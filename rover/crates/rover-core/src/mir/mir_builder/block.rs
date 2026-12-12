//! Lowering of blocks, statements, assignments and pattern bindings.

use super::*;

impl<'db> MirBuilder<'db> {
    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/block.rs#L9
    pub(super) fn ast_block_into_place(
        &mut self,
        block: MirBasicBlockImpl,
        ast_block: &ThirBlock,
        place: &MirPlace,
        span: &MirSpan,
    ) -> MirBuildResult<BlockAnd<()>> {
        self.in_scope(ast_block.destruction_scope.as_ref(), |this| {
            this.in_scope(Some(&ast_block.region_scope), |this| {
                this.ast_block_stmts_into_place(block, ast_block, place, span)
            })
        })
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/block.rs#L55
    fn ast_block_stmts_into_place(
        &mut self,
        block: MirBasicBlockImpl,
        ast_block: &ThirBlock,
        place: &MirPlace,
        span: &MirSpan,
    ) -> MirBuildResult<BlockAnd<()>> {
        let mut block = block;
        let outer_source_scope = self.source_scopes.source_scope.clone();
        let mut let_scope_count = 0;
        let source = self.source_info(span);
        for statement in &ast_block.statements {
            match &statement.kind {
                ThirStatementKind::Let {
                    remainder_scope,
                    init_scope,
                    pattern,
                    initializer,
                    else_block: None,
                } => {
                    self.push_scope(remainder_scope);
                    let_scope_count += 1;
                    let remainder_span = UtilsScopeExt::span(remainder_scope);
                    let visibility_scope =
                        self.source_scopes.new_source_scope(remainder_span.clone());
                    match initializer {
                        Some(initializer) => {
                            block = self
                                .in_scope(statement.destruction_scope.as_ref(), |this| {
                                    this.in_scope(Some(init_scope), |this| {
                                        this.declare_bindings(
                                            Some(visibility_scope.clone()),
                                            &remainder_span,
                                            pattern,
                                            None,
                                            Some((None, initializer.span.clone())),
                                        )?;
                                        this.expr_into_pattern(block, pattern, initializer)
                                    })
                                })?
                                .block;
                        }
                        None => {
                            block = self
                                .in_scope(statement.destruction_scope.as_ref(), |this| {
                                    this.in_scope(Some(init_scope), |this| {
                                        this.declare_bindings(
                                            Some(visibility_scope.clone()),
                                            &remainder_span,
                                            pattern,
                                            None,
                                            None,
                                        )?;
                                        Ok(block.and_unit())
                                    })
                                })?
                                .block;
                            Self::visit_primary_bindings(
                                pattern,
                                &mut |_, _, _, variable, span, _| {
                                    self.storage_live_binding(&block, variable, span, true)?;
                                    self.schedule_drop_for_binding(variable, span)
                                },
                            )?;
                        }
                    }
                    self.source_scopes.source_scope = visibility_scope;
                }
                ThirStatementKind::Expr { scope, expr } => {
                    block = self
                        .in_scope(statement.destruction_scope.as_ref(), |this| {
                            this.in_scope(Some(scope), |this| {
                                this.statement_expr(block, expr, Some(scope))
                            })
                        })?
                        .block;
                }
                ThirStatementKind::Let { .. } => {
                    return Err(MirBuildError::NotImplemented("let-else statements"));
                }
            }
        }

        let mut block_and = match &ast_block.expr {
            Some(expr) => self.expr_into_place(block, expr, place)?,
            None => {
                if place.local.ty.is_unit() {
                    self.push_assign_unit(&block, place, &source);
                }
                block.and_unit()
            }
        };

        for _ in 0..let_scope_count {
            block_and = self.pop_scope(block_and);
        }
        self.source_scopes.source_scope = outer_source_scope;

        Ok(block_and)
    }

    fn expr_into_pattern(
        &mut self,
        block: MirBasicBlockImpl,
        pattern: &ThirPat,
        initializer: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<()>> {
        match &pattern.kind {
            ThirPatKind::Binding {
                mode: ThirBindingMode::ByValue,
                variable,
                subpattern: None,
                ..
            } => {
                let place = self.storage_live_binding(&block, variable, &pattern.source, true)?;
                let block = self.expr_into_place(block, initializer, &place)?.block;
                let source = self.source_info(&pattern.source);
                block.push_fake_read(FakeReadCause::ForLet(None), place, source);
                self.schedule_drop_for_binding(variable, &pattern.source)?;
                Ok(block.and_unit())
            }
            _ => Err(MirBuildError::NotImplemented(
                "irrefutable destructuring patterns",
            )),
        }
    }

    pub(super) fn schedule_drop_for_binding(
        &mut self,
        variable: &LocalVar,
        _span: &MirSpan,
    ) -> MirBuildResult<()> {
        let local = self.var_local(variable)?;
        if let Some(scope) = self.region_scope_tree.get_variable_scope(variable) {
            self.schedule_drop(&scope, &local, DropKind::Value)?;
        }
        Ok(())
    }

    pub(super) fn storage_live_binding(
        &mut self,
        block: &MirBasicBlockImpl,
        variable: &LocalVar,
        source: &MirSpan,
        schedule_drop: bool,
    ) -> MirBuildResult<MirPlace> {
        let local = self.var_local(variable)?;
        block.push_storage_live(local.clone(), self.source_info(source));
        if schedule_drop && let Some(scope) = self.region_scope_tree.get_variable_scope(variable) {
            self.schedule_drop(&scope, &local, DropKind::Storage)?;
        }
        Ok(MirPlace::new(local, Vec::new()))
    }

    pub(super) fn var_local(&self, variable: &LocalVar) -> MirBuildResult<MirLocal> {
        match self.var_indices.get(variable) {
            Some(MirLocalForNode::One(local)) => Ok(local.clone()),
            Some(MirLocalForNode::ForGuard { .. }) => {
                Err(MirBuildError::NotImplemented("bindings in match guards"))
            }
            None => Err(illegal_state(format!(
                "Could not find variable: {}",
                variable.name(self.db)
            ))),
        }
    }

    pub(super) fn declare_bindings(
        &mut self,
        visibility_scope: Option<MirSourceScope>,
        scope_source: &MirSpan,
        pattern: &ThirPat,
        guard: Option<&ThirExpr>,
        match_place: Option<(Option<MirPlace>, MirSpan)>,
    ) -> MirBuildResult<Option<MirSourceScope>> {
        let mut actual_visibility_scope = visibility_scope;
        Self::visit_primary_bindings(
            pattern,
            &mut |mutability, name, mode, variable, span, ty| {
                let visibility_scope = match &actual_visibility_scope {
                    Some(scope) => scope.clone(),
                    None => {
                        let scope = self.source_scopes.new_source_scope(scope_source.clone());
                        actual_visibility_scope = Some(scope.clone());
                        scope
                    }
                };
                let source = self.source_info(span);
                self.declare_binding(
                    &source,
                    &visibility_scope,
                    mutability,
                    name,
                    mode,
                    variable,
                    ty,
                    match_place.clone(),
                    &pattern.source,
                );
                Ok(())
            },
        )?;
        if guard.is_some() {
            return Err(MirBuildError::NotImplemented("match guards"));
        }
        Ok(actual_visibility_scope)
    }

    #[allow(clippy::too_many_arguments)]
    fn declare_binding(
        &mut self,
        source: &MirSourceInfo,
        visibility_scope: &MirSourceScope,
        mutability: Mutability,
        name: &str,
        mode: &ThirBindingMode,
        variable: &LocalVar,
        variable_ty: &Ty,
        match_place: Option<(Option<MirPlace>, MirSpan)>,
        pattern_source: &MirSpan,
    ) {
        let debug_source = MirSourceInfo::new(source.span.clone(), visibility_scope.clone());
        let binding_mode = match mode {
            ThirBindingMode::ByValue => MirBindingMode::BindByValue(mutability),
            ThirBindingMode::ByRef { .. } => MirBindingMode::BindByReference(mutability),
        };
        let local_info = MirLocalInfo::User(MirClearCrossCrate::Set(MirBindingForm::Var(
            MirVarBindingForm::new(binding_mode, None, match_place, pattern_source.clone()),
        )));
        let local_for_arm_body = self.local_decls.new_local(
            mutability,
            false,
            Some(local_info),
            None,
            variable_ty.clone(),
            source.clone(),
        );
        self.var_debug_info.push(MirVarDebugInfo::new(
            name.into(),
            debug_source,
            Contents::Place(MirPlace::new(local_for_arm_body.clone(), Vec::new())),
            None,
        ));
        self.var_indices
            .insert(variable.clone(), MirLocalForNode::One(local_for_arm_body));
    }

    /// Visits all the primary bindings of a pattern, that is, the leftmost occurrence of each
    /// variable bound in it. A variable occurs more than once in an or-pattern.
    #[allow(clippy::type_complexity)]
    fn visit_primary_bindings(
        pattern: &ThirPat,
        action: &mut dyn FnMut(
            Mutability,
            &str,
            &ThirBindingMode,
            &LocalVar,
            &MirSpan,
            &Ty,
        ) -> MirBuildResult<()>,
    ) -> MirBuildResult<()> {
        match &pattern.kind {
            ThirPatKind::AscribeUserType => {
                Err(MirBuildError::NotImplemented("type ascription patterns"))
            }
            ThirPatKind::Binding {
                mutability,
                name,
                mode,
                variable,
                subpattern,
                is_primary,
                ..
            } => {
                if *is_primary {
                    action(
                        *mutability,
                        name,
                        mode,
                        variable,
                        &pattern.source,
                        &pattern.ty,
                    )?;
                }
                if let Some(subpattern) = subpattern {
                    Self::visit_primary_bindings(subpattern, action)?;
                }
                Ok(())
            }
            ThirPatKind::Const | ThirPatKind::Range | ThirPatKind::Wild => Ok(()),
            ThirPatKind::Deref { subpattern } => Self::visit_primary_bindings(subpattern, action),
            ThirPatKind::Slice => Err(MirBuildError::NotImplemented("slice patterns")),
            ThirPatKind::Leaf { subpatterns } | ThirPatKind::Variant { subpatterns, .. } => {
                for subpattern in subpatterns {
                    Self::visit_primary_bindings(&subpattern.pattern, action)?;
                }
                Ok(())
            }
            ThirPatKind::Array => Err(MirBuildError::NotImplemented("array patterns")),
            ThirPatKind::Or => Err(MirBuildError::NotImplemented("or-patterns")),
        }
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/stmt.rs#L11
    pub(super) fn statement_expr(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        statement_scope: Option<&Scope>,
    ) -> MirBuildResult<BlockAnd<()>> {
        let source = self.source_info(&expr.span);
        match &expr.kind {
            ThirExprKind::Scope {
                region_scope,
                expr: inner,
            } => self.in_scope(Some(region_scope), |this| {
                this.statement_expr(block, inner, statement_scope)
            }),
            ThirExprKind::Continue { label } => self.break_scope(
                block,
                None,
                &BreakableTarget::Continue {
                    scope: label.clone(),
                },
                &source,
            ),
            ThirExprKind::Break { label, expr: value } => self.break_scope(
                block,
                value.as_deref(),
                &BreakableTarget::Break {
                    scope: label.clone(),
                },
                &source,
            ),
            ThirExprKind::Return { value } => {
                self.break_scope(block, value.as_deref(), &BreakableTarget::Return, &source)
            }
            ThirExprKind::Assign { left, right } => match &**left {
                ThirAssignee::Place(left) => {
                    let BlockAnd {
                        block,
                        elem: rvalue,
                    } = self.to_local_rvalue(block, right)?;
                    let BlockAnd { block, elem: place } = self.to_place(block, left)?;
                    Ok(self.assign(block, place, &left.ty, rvalue, source))
                }
                ThirAssignee::Wild => {
                    let scope = self.scopes.topmost();
                    let result = self.to_temp(block, right, Some(&scope), Mutability::Mutable)?;
                    Ok(result.block.and_unit())
                }
                ThirAssignee::Destructure(_) => {
                    // `(a, b) = rhs` is lowered like `{ let (lhs0, lhs1) = rhs; a = lhs0; b = lhs1; }`,
                    // with the parts of the temporary holding `rhs` in place of the bindings.
                    let scope = self.scopes.topmost();
                    let BlockAnd { block, elem: temp } =
                        self.to_temp(block, right, Some(&scope), Mutability::Mutable)?;
                    self.destructuring_assign(block, left, temp.into_place())
                }
            },
            ThirExprKind::AssignOp { op, left, right } => {
                let BlockAnd { block, elem: right } = self.to_local_operand(block, right)?;
                let BlockAnd { block, elem: place } = self.to_place(block, left)?;
                let operands = block.and((MirOperand::Copy(place.clone()), right));
                let result = self.build_binary_op(operands, op, &left.ty, &expr.span)?;
                result.block.push_assign(place, result.elem, source);
                Ok(result.block.and_unit())
            }
            _ => {
                let Some(statement_scope) = statement_scope else {
                    return Err(illegal_state(
                        "Should not call `statement_expr` on a general expression without a \
                         statement scope",
                    ));
                };
                if let ThirExprKind::Block { block: ast_block } = &expr.kind
                    && ast_block.expr.is_some()
                {
                    return Err(MirBuildError::NotImplemented(
                        "blocks with a tail expression in statement position",
                    ));
                }

                let result =
                    self.to_temp(block, expr, Some(statement_scope), Mutability::Immutable)?;
                Ok(result.block.and_unit())
            }
        }
    }

    /// Assigns the parts of `source` to the places of `assignee`, left to right.
    fn destructuring_assign(
        &mut self,
        block: MirBasicBlockImpl,
        assignee: &ThirAssignee,
        source: MirPlace,
    ) -> MirBuildResult<BlockAnd<()>> {
        match assignee {
            ThirAssignee::Wild => Ok(block.and_unit()),
            ThirAssignee::Place(target) => {
                let BlockAnd { block, elem: place } = self.to_place(block, target)?;
                let operand = self.consume_by_copy_or_move(source);
                let source_info = self.source_info(&target.span);
                Ok(self.assign(
                    block,
                    place,
                    &target.ty,
                    MirRvalue::Use(operand),
                    source_info,
                ))
            }
            ThirAssignee::Destructure(parts) => {
                let mut block = block;
                for part in parts {
                    let mut projections = source.projections.clone();
                    projections.push(match part.projection {
                        ThirAssigneeProjection::Field(field_index) => MirProjectionElem::Field {
                            field_index,
                            elem: part.ty.clone(),
                        },
                        ThirAssigneeProjection::ConstantIndex {
                            offset,
                            min_length,
                            from_end,
                        } => MirProjectionElem::ConstantIndex {
                            offset,
                            min_length,
                            from_end,
                        },
                    });
                    let part_place = MirPlace::new(source.local.clone(), projections);
                    block = self
                        .destructuring_assign(block, &part.assignee, part_place)?
                        .block;
                }
                Ok(block.and_unit())
            }
        }
    }

    /// Assigns `rvalue` to `place` of type `ty`, dropping the previous value first if needed.
    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/scope.rs#L1149
    fn assign(
        &mut self,
        block: MirBasicBlockImpl,
        place: MirPlace,
        ty: &Ty,
        rvalue: MirRvalue,
        source: MirSourceInfo,
    ) -> BlockAnd<()> {
        if !ty.needs_drop() {
            block.push_assign(place, rvalue, source);
            return block.and_unit();
        }
        let assign = self.basic_blocks.new(false);
        assign.push_assign(place.clone(), rvalue, source.clone());
        block.terminate_with_drop(place, assign.clone(), None, Some(source));
        self.diverge_from(&block);
        assign.and_unit()
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/scope.rs#L610
    fn break_scope(
        &mut self,
        block: MirBasicBlockImpl,
        value: Option<&ThirExpr>,
        target: &BreakableTarget,
        source: &MirSourceInfo,
    ) -> MirBuildResult<BlockAnd<()>> {
        let break_index = match target {
            BreakableTarget::Return => {
                let return_place = self.local_decls.return_place();
                match self.scopes.breakable_scope(0) {
                    Some(scope) if scope.break_destination == return_place => 0,
                    _ => return Err(illegal_state("`return` in item with no return scope")),
                }
            }
            BreakableTarget::Break { scope } | BreakableTarget::Continue { scope } => self
                .scopes
                .breakable_scope_index(scope)
                .ok_or_else(|| illegal_state("No enclosing breakable scope found"))?,
        };
        let breakable_scope = self
            .scopes
            .breakable_scope(break_index)
            .ok_or_else(|| illegal_state("No enclosing breakable scope found"))?;
        let breakable_region_scope = breakable_scope.scope.clone();
        let destination = match target {
            BreakableTarget::Continue { .. } => None,
            BreakableTarget::Break { .. } | BreakableTarget::Return => {
                Some(breakable_scope.break_destination.clone())
            }
        };

        let block = match (&destination, value) {
            (Some(destination), Some(value)) => {
                self.expr_into_place(block, value, destination)?.block
            }
            (Some(destination), None) => {
                self.push_assign_unit(&block, destination, source);
                block
            }
            (None, None) => block,
            (None, Some(_)) => {
                return Err(illegal_state("`continue` can't have a value"));
            }
        };

        let drops_to_schedule = self.drops_after(&breakable_region_scope);
        let breakable_scope = self
            .scopes
            .breakable_scope_mut(break_index)
            .ok_or_else(|| illegal_state("No enclosing breakable scope found"))?;
        let drops = match destination {
            Some(_) => &mut breakable_scope.break_drops,
            None => breakable_scope
                .continue_drops
                .as_mut()
                .ok_or_else(|| illegal_state("`continue` outside of a loop"))?,
        };
        let mut drop_node = drops.root;
        for drop in drops_to_schedule {
            drop_node = drops.add_drop(drop, drop_node);
        }
        drops.add_entry(block.clone(), drop_node);
        block.set_terminator_source(source.clone());
        Ok(self.basic_blocks.new(false).and_unit())
    }

    pub(super) fn push_assign_unit(
        &mut self,
        block: &MirBasicBlockImpl,
        place: &MirPlace,
        source: &MirSourceInfo,
    ) {
        block.push_assign(
            place.clone(),
            MirRvalue::Use(MirOperand::Constant(MirConstant::zero_sized(
                Ty::unit(),
                source.span.clone(),
            ))),
            source.clone(),
        );
    }
}
