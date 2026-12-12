//! Lowering of `match`, `if let` and boolean conditions: candidate simplification and tests.

use super::*;

impl<'db> MirBuilder<'db> {
    pub(super) fn then_else_break(
        &mut self,
        block: MirBasicBlockImpl,
        cond: &ThirExpr,
        temp_scope_override: Option<&Scope>,
        break_scope: &Scope,
        variable_source: &MirSourceInfo,
    ) -> MirBuildResult<BlockAnd<()>> {
        match &cond.kind {
            ThirExprKind::Scope { region_scope, expr } => {
                self.in_scope(Some(region_scope), |this| {
                    this.then_else_break(
                        block,
                        expr,
                        temp_scope_override,
                        break_scope,
                        variable_source,
                    )
                })
            }
            ThirExprKind::Logical {
                op: LogicOp::And,
                left,
                right,
            } => {
                let left_then_block = self
                    .then_else_break(
                        block,
                        left,
                        temp_scope_override,
                        break_scope,
                        variable_source,
                    )?
                    .block;
                self.then_else_break(
                    left_then_block,
                    right,
                    temp_scope_override,
                    break_scope,
                    variable_source,
                )
            }
            ThirExprKind::Let { pat, expr } => self.lower_let_expr(
                block,
                expr,
                pat,
                break_scope,
                Some(&variable_source.scope),
                &variable_source.span,
                true,
            ),
            _ => {
                let temp_scope = match temp_scope_override {
                    Some(scope) => scope.clone(),
                    None => self.scopes.topmost(),
                };
                let BlockAnd { block, elem: temp } =
                    self.to_temp(block, cond, Some(&temp_scope), Mutability::Mutable)?;
                let operand = MirOperand::Move(MirPlace::new(temp, Vec::new()));
                let then_block = self.basic_blocks.new(false);
                let else_block = self.basic_blocks.new(false);
                let source = self.source_info(&cond.span);
                block.terminate_with_if(
                    operand,
                    then_block.clone(),
                    else_block.clone(),
                    Some(source.clone()),
                );
                self.break_for_else(&else_block, break_scope, &source)?;
                Ok(then_block.and_unit())
            }
        }
    }

    pub(super) fn break_for_else(
        &mut self,
        block: &MirBasicBlockImpl,
        break_scope: &Scope,
        source: &MirSourceInfo,
    ) -> MirBuildResult<()> {
        let drops = self.drops_after(break_scope);
        let if_then_scope = self
            .scopes
            .if_then_scope
            .as_mut()
            .ok_or_else(|| illegal_state("No enclosing if-then scope found"))?;
        let mut drop_node = if_then_scope.else_drops.root;
        for drop in drops {
            drop_node = if_then_scope.else_drops.add_drop(drop, drop_node);
        }
        if_then_scope.else_drops.add_entry(block.clone(), drop_node);
        block.set_terminator_source(source.clone());
        Ok(())
    }

    /// The drops of all the scopes nested in the innermost scope `scope`, outermost first.
    pub(super) fn drops_after(&self, scope: &Scope) -> Vec<building::Drop> {
        let skip = self.scopes.scope_index(scope).map_or(0, |index| index + 1);
        self.scopes
            .scopes(false)
            .skip(skip)
            .flat_map(|scope| scope.drops().cloned())
            .collect()
    }

    pub(super) fn match_expr(
        &mut self,
        block: MirBasicBlockImpl,
        destination: &MirPlace,
        span: &MirSpan,
        scrutinee: &ThirExpr,
        arms: &[MirArm],
    ) -> MirBuildResult<BlockAnd<()>> {
        let BlockAnd {
            block,
            elem: scrutinee_place,
        } = self.lower_scrutinee(block, scrutinee)?;

        let mut candidates = arms
            .iter()
            .map(|arm| {
                MirCandidate::new(
                    scrutinee_place.clone(),
                    arm.pattern.clone(),
                    arm.guard.is_some(),
                )
            })
            .collect::<Vec<_>>();
        let match_has_guard = candidates.iter().any(|it| it.has_guard);

        let match_keyword = span
            .reference()
            .and_then(|it| it.node()?.cast::<RsMatchExpr>())
            .and_then(|it| it.syntax_node(self.db).match_())
            .ok_or_else(|| {
                illegal_state("The span of a match does not refer to a match expression")
            })?;
        let match_start_span = MirSpan::Full(MirSpanReference::token(&match_keyword));
        self.lower_match_tree(
            block,
            &scrutinee.span,
            &match_start_span,
            match_has_guard,
            &mut candidates,
        )?;

        let arm_candidates = arms.iter().zip(candidates.iter()).collect::<Vec<_>>();
        let outer_source_info = self.source_info(span);
        self.lower_match_arms(
            destination,
            &scrutinee_place,
            &scrutinee.span,
            &arm_candidates,
            &outer_source_info,
        )
    }

    pub(super) fn lower_scrutinee(
        &mut self,
        block: MirBasicBlockImpl,
        scrutinee: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<PlaceBuilder>> {
        let result = self.to_place_builder(block, scrutinee)?;
        if let Some(scrutinee_place) = result.elem.try_to_place() {
            let cause = FakeReadCause::ForMatchedPlace(None);
            let source_info = self.source_info(&scrutinee.span);
            result
                .block
                .push_fake_read(cause, scrutinee_place, source_info);
        }
        Ok(result)
    }

    pub(super) fn lower_match_tree(
        &mut self,
        block: MirBasicBlockImpl,
        scrutinee_span: &MirSpan,
        match_start_span: &MirSpan,
        _match_has_guard: bool,
        candidates: &mut [MirCandidate],
    ) -> MirBuildResult<()> {
        let mut otherwise = None;
        let mut candidate_refs = candidates.iter_mut().collect::<Vec<_>>();
        self.match_candidates(
            match_start_span,
            scrutinee_span,
            block,
            &mut otherwise,
            &mut candidate_refs,
        )?;

        if let Some(otherwise) = otherwise {
            let source_info = self.source_info(scrutinee_span);
            otherwise.terminate_with_unreachable(Some(source_info));
        }

        // Link each leaf candidate to the `pre_binding_block` of the next one.
        let mut leaves = Vec::new();
        for candidate in candidates.iter_mut() {
            collect_leaves(candidate, &mut leaves);
        }
        for index in 1..leaves.len() {
            let next_pre_binding_block = leaves[index].pre_binding_block.clone();
            leaves[index - 1].next_candidate_pre_binding_block = next_pre_binding_block;
        }

        Ok(())
    }

    /// Lowers the bindings, guards and arm bodies of a `match` expression whose decision tree
    /// has already been created by `lower_match_tree`. `outer_source_info` is the source info
    /// of the whole match.
    fn lower_match_arms(
        &mut self,
        destination: &MirPlace,
        scrutinee_place_builder: &PlaceBuilder,
        scrutinee_span: &MirSpan,
        arm_candidates: &[(&MirArm, &MirCandidate)],
        outer_source_info: &MirSourceInfo,
    ) -> MirBuildResult<BlockAnd<()>> {
        let mut arm_end_blocks = Vec::with_capacity(arm_candidates.len());
        for &(arm, candidate) in arm_candidates {
            let match_scope = self.local_scope();
            let arm_end_block = self.in_scope(Some(&arm.scope), |this| {
                let match_place = scrutinee_place_builder
                    .try_to_place()
                    .map(|place| (Some(place), scrutinee_span.clone()));
                let scope = this.declare_bindings(
                    None,
                    &arm.span,
                    &arm.pattern,
                    arm.guard.as_ref(),
                    match_place,
                )?;

                let arm_block = this.bind_pattern(
                    outer_source_info,
                    candidate,
                    scrutinee_span,
                    Some((arm, &match_scope)),
                    false,
                )?;

                if let Some(scope) = scope {
                    this.source_scopes.source_scope = scope;
                }

                this.expr_into_place(arm_block, &arm.body, destination)
            })?;
            arm_end_blocks.push(arm_end_block);
        }

        // All the arm blocks will rejoin here.
        let end_block = self.basic_blocks.new(false);
        let end_brace = self.source_info(&outer_source_info.span.end_point());
        for arm_block in arm_end_blocks {
            let block = arm_block.block;
            let last_location = block.statements().last().map(|it| it.source.clone());
            block.terminate_with_goto(
                end_block.clone(),
                Some(last_location.unwrap_or_else(|| end_brace.clone())),
            );
        }

        self.source_scopes.source_scope = outer_source_info.scope.clone();
        Ok(end_block.and_unit())
    }

    /// Binds the variables and ascribes types for a given `match` arm or `let` binding, checking
    /// the guard if there is one. `arm_match_scope` is `Some` if and only if this is called for
    /// a `match` arm.
    pub(super) fn bind_pattern(
        &mut self,
        _outer_source_info: &MirSourceInfo,
        candidate: &MirCandidate,
        scrutinee_span: &MirSpan,
        arm_match_scope: Option<(&MirArm, &Scope)>,
        storages_alive: bool,
    ) -> MirBuildResult<MirBasicBlockImpl> {
        if candidate.subcandidates.is_empty() {
            // Avoid generating another `BasicBlock` when we only have one candidate.
            self.bind_and_guard_matched_candidate(
                candidate,
                &[],
                scrutinee_span,
                arm_match_scope,
                true,
                storages_alive,
            )
        } else {
            Err(MirBuildError::NotImplemented("binding of or-patterns"))
        }
    }

    fn bind_and_guard_matched_candidate(
        &mut self,
        candidate: &MirCandidate,
        parent_bindings: &[MirBinding],
        _scrutinee_span: &MirSpan,
        arm_match_scope: Option<(&MirArm, &Scope)>,
        schedule_drops: bool,
        storages_alive: bool,
    ) -> MirBuildResult<MirBasicBlockImpl> {
        debug_assert!(candidate.match_pairs.is_empty());
        let candidate_source_info = self.source_info(&candidate.span);
        let mut block = candidate
            .pre_binding_block
            .clone()
            .ok_or_else(|| illegal_state("A matched candidate has no pre-binding block"))?;
        if let Some(next_candidate_pre_binding_block) = &candidate.next_candidate_pre_binding_block
        {
            let fresh_block = self.basic_blocks.new(false);
            block.terminate_with_false_edges(
                fresh_block.clone(),
                Some(next_candidate_pre_binding_block.clone()),
                Some(candidate_source_info),
            );
            block = fresh_block;
        }

        if arm_match_scope.is_some_and(|(arm, _)| arm.guard.is_some()) {
            return Err(MirBuildError::NotImplemented("match guards"));
        }
        let bindings = parent_bindings
            .iter()
            .chain(&candidate.bindings)
            .cloned()
            .collect::<Vec<_>>();
        self.bind_matched_candidate_for_arm_body(
            &block,
            schedule_drops,
            &bindings,
            storages_alive,
        )?;
        Ok(block)
    }

    fn bind_matched_candidate_for_arm_body(
        &mut self,
        block: &MirBasicBlockImpl,
        schedule_drops: bool,
        bindings: &[MirBinding],
        storages_alive: bool,
    ) -> MirBuildResult<()> {
        for binding in bindings {
            let source_info = self.source_info(&binding.span);
            let local = if storages_alive {
                // Here storages are already alive, probably because this is a binding from
                // let-else. We just need to schedule drop for the value.
                self.var_local(&binding.variable)?.into_place()
            } else {
                self.storage_live_binding(block, &binding.variable, &binding.span, schedule_drops)?
            };
            if schedule_drops {
                self.schedule_drop_for_binding(&binding.variable, &binding.span)?;
            }
            let rvalue = match &binding.binding_mode {
                ThirBindingMode::ByValue => {
                    MirRvalue::Use(self.consume_by_copy_or_move(binding.source.clone()))
                }
                ThirBindingMode::ByRef { kind } => MirRvalue::Ref {
                    borrow_kind: *kind,
                    place: binding.source.clone(),
                },
            };
            block.push_assign(local, rvalue, source_info);
        }
        Ok(())
    }

    fn match_candidates(
        &mut self,
        span: &MirSpan,
        scrutinee_span: &MirSpan,
        start_block: MirBasicBlockImpl,
        otherwise_block: &mut Option<MirBasicBlockImpl>,
        candidates: &mut [&mut MirCandidate],
    ) -> MirBuildResult<()> {
        let mut split_or_candidate = false;
        for candidate in candidates.iter_mut() {
            if self.simplify_candidate(candidate)? {
                split_or_candidate = true;
            }
        }

        if split_or_candidate {
            let mut new_candidates = Vec::new();
            for candidate in candidates.iter_mut() {
                collect_leaves(candidate, &mut new_candidates);
            }
            self.match_simplified_candidates(
                span,
                scrutinee_span,
                start_block,
                otherwise_block,
                &mut new_candidates,
            )
        } else {
            self.match_simplified_candidates(
                span,
                scrutinee_span,
                start_block,
                otherwise_block,
                candidates,
            )
        }
    }

    fn simplify_candidate(&mut self, candidate: &mut MirCandidate) -> MirBuildResult<bool> {
        let mut existing_bindings = mem::take(&mut candidate.bindings);
        let mut new_bindings = Vec::new();
        loop {
            let match_pairs = mem::take(&mut candidate.match_pairs);

            if let [match_pair] = match_pairs.as_slice()
                && let ThirPatKind::Or = match_pair.pattern.kind
            {
                return Err(MirBuildError::NotImplemented("or-patterns"));
            }

            let mut changed = false;
            for match_pair in match_pairs {
                if self.simplify_match_pair(&match_pair, candidate)? {
                    changed = true;
                } else {
                    candidate.match_pairs.push(match_pair);
                }
            }

            // Order is important: https://github.com/rust-lang/rust/issues/69971
            let mut bindings = mem::take(&mut candidate.bindings);
            bindings.append(&mut new_bindings);
            new_bindings = bindings;

            if !changed {
                existing_bindings.append(&mut new_bindings);
                candidate.bindings = existing_bindings;
                // Move or-patterns to the end, because they can result in us creating additional
                // candidates, so we want to test them as late as possible.
                candidate
                    .match_pairs
                    .sort_by_key(|it| matches!(it.pattern.kind, ThirPatKind::Or));
                // If we were not able to simplify any, we are done.
                return Ok(false);
            }
        }
    }

    fn simplify_match_pair(
        &mut self,
        match_pair: &MirMatchPair,
        candidate: &mut MirCandidate,
    ) -> MirBuildResult<bool> {
        match &match_pair.pattern.kind {
            ThirPatKind::AscribeUserType | ThirPatKind::Wild => Ok(true),
            ThirPatKind::Binding {
                mode,
                variable,
                subpattern,
                ..
            } => {
                if let Some(source) = match_pair.place.try_to_place() {
                    candidate.bindings.push(MirBinding::new(
                        match_pair.pattern.source.clone(),
                        source,
                        variable.clone(),
                        mode.clone(),
                    ));
                }
                if subpattern.is_some() {
                    return Err(MirBuildError::NotImplemented("bindings with subpatterns"));
                }
                Ok(true)
            }
            ThirPatKind::Const => Err(MirBuildError::NotImplemented("constant patterns")),
            ThirPatKind::Range => Err(MirBuildError::NotImplemented("range patterns")),
            ThirPatKind::Slice => Err(MirBuildError::NotImplemented("slice patterns")),
            ThirPatKind::Variant {
                item,
                variant_index,
                subpatterns,
            } => {
                let irrefutable = item.variants(self.db).len() == 1;
                if irrefutable {
                    let place_builder =
                        match_pair
                            .place
                            .clone()
                            .downcast(self.db, item, *variant_index);
                    candidate
                        .match_pairs
                        .extend(self.field_match_pairs(&place_builder, subpatterns));
                    Ok(true)
                } else {
                    Ok(false)
                }
            }
            ThirPatKind::Array => Err(MirBuildError::NotImplemented("array patterns")),
            ThirPatKind::Leaf { subpatterns } => {
                candidate
                    .match_pairs
                    .extend(self.field_match_pairs(&match_pair.place, subpatterns));
                Ok(true)
            }
            ThirPatKind::Deref { subpattern } => {
                let place_builder = match_pair.place.clone().deref();
                candidate
                    .match_pairs
                    .push(MirMatchPair::new(place_builder, (**subpattern).clone()));
                Ok(true)
            }
            ThirPatKind::Or => Err(MirBuildError::NotImplemented("or-patterns")),
        }
    }

    fn field_match_pairs(
        &self,
        place: &PlaceBuilder,
        subpatterns: &[ThirFieldPat],
    ) -> Vec<MirMatchPair> {
        subpatterns
            .iter()
            .map(|it| {
                let place = place.clone_project(MirProjectionElem::Field {
                    field_index: it.field,
                    elem: it.pattern.ty.clone(),
                });
                MirMatchPair::new(place, it.pattern.clone())
            })
            .collect()
    }

    fn match_simplified_candidates(
        &mut self,
        span: &MirSpan,
        scrutinee_span: &MirSpan,
        start_block: MirBasicBlockImpl,
        otherwise_block: &mut Option<MirBasicBlockImpl>,
        candidates: &mut [&mut MirCandidate],
    ) -> MirBuildResult<()> {
        let matched_count = candidates
            .iter()
            .take_while(|it| it.match_pairs.is_empty())
            .count();
        let (matched_candidates, unmatched_candidates) = candidates.split_at_mut(matched_count);

        let block = if matched_candidates.is_empty() {
            start_block
        } else {
            match self.select_matched_candidates(matched_candidates, start_block) {
                Some(block) => block,
                None => {
                    if unmatched_candidates.is_empty() {
                        // Any remaining candidates are unreachable.
                        return Ok(());
                    }
                    self.basic_blocks.new(false)
                }
            }
        };

        if unmatched_candidates.is_empty() {
            match otherwise_block {
                Some(otherwise_block) => {
                    let source_info = self.source_info(span);
                    block.terminate_with_goto(otherwise_block.clone(), Some(source_info));
                }
                None => *otherwise_block = Some(block),
            }
            return Ok(());
        }

        self.test_candidates_with_or(
            span,
            scrutinee_span,
            unmatched_candidates,
            block,
            otherwise_block,
        )
    }

    fn select_matched_candidates(
        &mut self,
        matched_candidates: &mut [&mut MirCandidate],
        start_block: MirBasicBlockImpl,
    ) -> Option<MirBasicBlockImpl> {
        debug_assert!(!matched_candidates.is_empty());
        debug_assert!(
            matched_candidates
                .iter()
                .all(|it| it.subcandidates.is_empty())
        );

        let fully_matched_with_guard = matched_candidates
            .iter()
            .position(|it| !it.has_guard)
            .unwrap_or(matched_candidates.len().saturating_sub(1));
        let reachable_count = (fully_matched_with_guard + 1).min(matched_candidates.len());
        let (reachable_candidates, unreachable_candidates) =
            matched_candidates.split_at_mut(reachable_count);

        let mut next_prebinding = start_block;
        for candidate in reachable_candidates.iter_mut() {
            debug_assert!(candidate.otherwise_block.is_none());
            debug_assert!(candidate.pre_binding_block.is_none());
            candidate.pre_binding_block = Some(next_prebinding.clone());
            if candidate.has_guard {
                // Create the otherwise block for this candidate, which is the pre-binding block
                // for the next candidate.
                next_prebinding = self.basic_blocks.new(false);
                candidate.otherwise_block = Some(next_prebinding.clone());
            }
        }

        for candidate in unreachable_candidates.iter_mut() {
            debug_assert!(candidate.pre_binding_block.is_none());
            candidate.pre_binding_block = Some(self.basic_blocks.new(false));
        }

        reachable_candidates
            .last()
            .and_then(|it| it.otherwise_block.clone())
    }

    fn test_candidates_with_or(
        &mut self,
        span: &MirSpan,
        scrutinee_span: &MirSpan,
        candidates: &mut [&mut MirCandidate],
        block: MirBasicBlockImpl,
        otherwise_block: &mut Option<MirBasicBlockImpl>,
    ) -> MirBuildResult<()> {
        let first_is_or = candidates
            .first()
            .and_then(|it| it.match_pairs.first())
            .is_some_and(|it| matches!(it.pattern.kind, ThirPatKind::Or));
        if !first_is_or {
            return self.test_candidates(span, scrutinee_span, candidates, block, otherwise_block);
        }

        Err(MirBuildError::NotImplemented("or-patterns"))
    }

    fn test_candidates(
        &mut self,
        span: &MirSpan,
        scrutinee_span: &MirSpan,
        candidates: &mut [&mut MirCandidate],
        block: MirBasicBlockImpl,
        otherwise_block: &mut Option<MirBasicBlockImpl>,
    ) -> MirBuildResult<()> {
        // Extract the match-pair from the highest priority candidate.
        let match_pair = candidates
            .first()
            .and_then(|it| it.match_pairs.first())
            .ok_or_else(|| illegal_state("Tested candidate has no match pairs"))?;
        let mut test = building::MirTest::test(self.db, match_pair);
        let match_place = match_pair.place.clone();

        // Most of the time, the test to perform is simply a function of the main candidate; but
        // for a test like `SwitchInt`, we may want to add cases based on the candidates that are
        // available.
        match &mut test.kind {
            MirTestKind::Switch { variants, .. } => {
                for candidate in candidates.iter() {
                    if !building::add_variants_to_switch(&match_place, candidate, variants) {
                        break;
                    }
                }
            }
            MirTestKind::SwitchInt => {
                return Err(MirBuildError::NotImplemented("switch on integers"));
            }
            MirTestKind::Eq => return Err(MirBuildError::NotImplemented("equality tests")),
            MirTestKind::Range => return Err(MirBuildError::NotImplemented("range tests")),
            MirTestKind::Len => return Err(MirBuildError::NotImplemented("length tests")),
        }

        // Perform the test, branching to one of N blocks. For each of those N possible outcomes,
        // create an (initially empty) vector of candidates. Those are the candidates that still
        // apply if the test has that particular outcome.
        //
        // Sort the candidates into the appropriate vector of `target_candidates`. Note that at
        // some point we may encounter a candidate where the test is not relevant; at that point,
        // we stop sorting.
        let mut target_indices = Vec::new();
        for candidate in candidates.iter_mut() {
            match building::sort_candidate(self.db, &match_place, &test, candidate) {
                Some(index) => target_indices.push(index),
                None => break,
            }
        }
        // At least the first candidate ought to be tested.
        debug_assert!(!target_indices.is_empty());

        let (sorted_candidates, remaining_candidates) =
            candidates.split_at_mut(target_indices.len());
        let mut target_candidates = (0..test.targets(self.db))
            .map(|_| Vec::new())
            .collect::<Vec<Vec<&mut MirCandidate>>>();
        for (candidate, index) in sorted_candidates.iter_mut().zip(target_indices) {
            let target = target_candidates
                .get_mut(index)
                .ok_or_else(|| illegal_state("Candidate sorted into a nonexistent target"))?;
            target.push(&mut **candidate);
        }

        // The `Switch` test builds its target blocks before emitting any statement, so they can
        // be built up front, which lets errors propagate.
        let mut own_remainder_start = None;
        let remainder_start = if remaining_candidates.is_empty() {
            &mut *otherwise_block
        } else {
            &mut own_remainder_start
        };
        let mut target_blocks = Vec::with_capacity(target_candidates.len());
        for mut candidates in target_candidates {
            if candidates.is_empty() {
                let block = match remainder_start {
                    Some(block) => block.clone(),
                    None => {
                        let block = self.basic_blocks.new(false);
                        *remainder_start = Some(block.clone());
                        block
                    }
                };
                target_blocks.push(block);
            } else {
                let candidate_start = self.basic_blocks.new(false);
                self.match_candidates(
                    span,
                    scrutinee_span,
                    candidate_start.clone(),
                    remainder_start,
                    &mut candidates,
                )?;
                target_blocks.push(candidate_start);
            }
        }

        if !remaining_candidates.is_empty() {
            let remainder_block = match own_remainder_start {
                Some(block) => block,
                None => self.basic_blocks.new(false),
            };
            self.match_candidates(
                span,
                scrutinee_span,
                remainder_block,
                otherwise_block,
                remaining_candidates,
            )?;
        }

        self.perform_test(
            span.clone(),
            scrutinee_span.clone(),
            &block,
            &match_place,
            &test,
            move |_| target_blocks,
        );
        Ok(())
    }
}
