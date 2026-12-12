//! Scope management: breakable and if-then scopes, drop scheduling and unwinding.

use super::*;

impl<'db> MirBuilder<'db> {
    pub(super) fn local_scope(&self) -> Scope {
        self.scopes.topmost()
    }

    pub(super) fn in_scope<T>(
        &mut self,
        scope: Option<&Scope>,
        body: impl FnOnce(&mut Self) -> MirBuildResult<BlockAnd<T>>,
    ) -> MirBuildResult<BlockAnd<T>> {
        let source_scope = self.source_scopes.source_scope.clone();
        if let Some(scope) = scope {
            self.push_scope(scope);
        }
        let mut result = body(self)?;
        if scope.is_some() {
            result = self.pop_scope(result);
        }
        self.source_scopes.source_scope = source_scope;
        Ok(result)
    }

    pub(super) fn in_if_then_scope<T>(
        &mut self,
        scope: &Scope,
        source: &MirSpan,
        body: impl FnOnce(&mut Self) -> MirBuildResult<BlockAnd<T>>,
    ) -> MirBuildResult<BlockAnd<MirBasicBlockImpl>> {
        let previous_scope = self
            .scopes
            .if_then_scope
            .replace(IfThenScope::new(scope.clone(), DropTree::new()));
        let then_block = body(self)?.block;
        let mut if_then_scope = mem::replace(&mut self.scopes.if_then_scope, previous_scope)
            .ok_or_else(|| illegal_state("The if-then scope has been lost"))?;
        let else_block = match self.build_exit_tree(
            &mut if_then_scope.else_drops,
            &if_then_scope.scope,
            source,
            None,
        ) {
            Some(else_block) => else_block.block,
            None => self.basic_blocks.new(false),
        };
        Ok(then_block.and(else_block))
    }

    pub(super) fn in_breakable_scope(
        &mut self,
        loop_block: Option<MirBasicBlockImpl>,
        break_destination: &MirPlace,
        span: &MirSpan,
        action: impl FnOnce(&mut Self) -> MirBuildResult<Option<BlockAnd<()>>>,
    ) -> MirBuildResult<BlockAnd<()>> {
        let region_scope = self.scopes.topmost();
        let scope = BreakableScope::new(
            region_scope.clone(),
            break_destination.clone(),
            DropTree::new(),
            loop_block.as_ref().map(|_| DropTree::new()),
        );
        self.scopes.push_breakable(scope);
        let normal_exit_block = action(self)?;
        let mut scope = self
            .scopes
            .pop_breakable()
            .ok_or_else(|| illegal_state("The breakable scope has been lost"))?;
        let break_block = self.build_exit_tree(&mut scope.break_drops, &region_scope, span, None);
        if let Some(continue_drops) = &mut scope.continue_drops {
            self.build_exit_tree(continue_drops, &region_scope, span, loop_block);
        }
        match (normal_exit_block, break_block) {
            (Some(normal_exit_block), None) => Ok(normal_exit_block),
            (None, Some(break_block)) => Ok(break_block),
            (Some(normal_exit_block), Some(break_block)) => {
                let target = self.basic_blocks.new(false);
                let source = self.source_info(span);
                normal_exit_block
                    .block
                    .terminate_with_goto(target.clone(), Some(source.clone()));
                break_block
                    .block
                    .terminate_with_goto(target.clone(), Some(source));
                Ok(target.and_unit())
            }
            (None, None) => Ok(self.basic_blocks.new(false).and_unit()),
        }
    }

    fn build_exit_tree(
        &mut self,
        drops: &mut DropTree,
        _else_scope: &Scope,
        _source: &MirSpan,
        continue_block: Option<MirBasicBlockImpl>,
    ) -> Option<BlockAnd<()>> {
        let blocks = drops.build_mir(ExitScopes::new(&mut self.basic_blocks), continue_block);
        blocks
            .get(&drops.root)
            .map(|block| block.clone().and_unit())
    }

    pub(super) fn push_scope(&mut self, region_scope: &Scope) {
        self.scopes.push(MirScope::new(
            self.source_scopes.source_scope.clone(),
            region_scope.clone(),
        ));
    }

    pub(super) fn pop_scope<T>(&mut self, block_and: BlockAnd<T>) -> BlockAnd<T> {
        match self.scopes.pop() {
            Some(scope) => self.build_drops(block_and, &scope),
            None => {
                tracing::error!("Popping a scope from an empty scope stack");
                block_and
            }
        }
    }

    fn build_drops<T>(&mut self, block_and: BlockAnd<T>, scope: &MirScope) -> BlockAnd<T> {
        for drop in scope.reversed_drops() {
            match drop.kind {
                DropKind::Value => {}
                DropKind::Storage => {
                    block_and
                        .block
                        .push_storage_dead(drop.local.clone(), drop.source.clone());
                }
            }
        }
        block_and
    }

    pub(super) fn assert(
        &mut self,
        block: &MirBasicBlockImpl,
        cond: MirOperand,
        expected: bool,
        span: &MirSpan,
        msg: MirAssertKind,
    ) -> MirBasicBlockImpl {
        let success_block = self.basic_blocks.new(false);
        block.terminate_with_assert(
            cond,
            expected,
            success_block.clone(),
            Some(self.source_info(span)),
            msg,
        );
        self.diverge_from(block);
        success_block
    }

    pub(super) fn diverge_from(&mut self, block: &MirBasicBlockImpl) {
        let next_drop = self.diverge_cleanup();
        self.scopes.unwind_drops.add_entry(block.clone(), next_drop);
    }

    fn diverge_cleanup(&mut self) -> DropNode {
        let target = self.scopes.topmost();
        self.diverge_cleanup_with_target(&target)
    }

    fn diverge_cleanup_with_target(&mut self, target: &Scope) -> DropNode {
        let root = self.scopes.unwind_drops.root;
        let Some(target_index) = self.scopes.scope_index(target) else {
            return root;
        };
        let (drop, scope_index) = self
            .scopes
            .scopes(false)
            .take(target_index + 1)
            .enumerate()
            .filter_map(|(index, scope)| scope.cached_unwind_drop().map(|drop| (drop, index)))
            .last()
            .unwrap_or((root, 0));

        if scope_index > target_index {
            return drop;
        }

        for scope in self
            .scopes
            .scopes_mut(false)
            .take(target_index + 1)
            .skip(scope_index)
        {
            scope.set_cached_unwind_drop(drop);
        }

        drop
    }

    pub(super) fn schedule_drop(
        &mut self,
        region_scope: &Scope,
        local: &MirLocal,
        drop_kind: DropKind,
    ) -> MirBuildResult<()> {
        let needs_drop = match drop_kind {
            DropKind::Value => {
                if !local.ty.needs_drop() {
                    return Ok(());
                }
                true
            }
            DropKind::Storage => false,
        };

        for scope in self.scopes.scopes_mut(true) {
            if needs_drop {
                scope.invalidate_caches();
            }
            if scope.region_scope == *region_scope {
                let source_info = MirSourceInfo::new(
                    UtilsScopeExt::span(region_scope).end_point(),
                    scope.source_scope.clone(),
                );
                scope.add_drop(building::Drop::new(local.clone(), drop_kind, source_info));
                return Ok(());
            }
        }

        Err(illegal_state("Corresponding scope is not found"))
    }
}
