//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/building/Scopes.kt

use crate::mir::building::{BreakableScope, DropTree, IfThenScope, MirScope};
use crate::types::regions::Scope;

#[derive(Debug, Clone, Default)]
pub struct Scopes {
    pub if_then_scope: Option<IfThenScope>,
    pub unwind_drops: DropTree,
    breakable_scopes: Vec<BreakableScope>,
    stack: Vec<MirScope>,
}

impl Scopes {
    pub fn new() -> Scopes {
        Scopes::default()
    }

    pub fn push(&mut self, scope: MirScope) {
        self.stack.push(scope);
    }

    pub fn pop(&mut self) -> Option<MirScope> {
        self.stack.pop()
    }

    pub fn topmost(&self) -> Scope {
        self.last().region_scope.clone()
    }

    pub fn last(&self) -> &MirScope {
        self.stack
            .last()
            .expect("invariant: scope stack is not empty")
    }

    pub fn scope_index(&self, scope: &Scope) -> Option<usize> {
        self.stack.iter().rposition(|it| it.region_scope == *scope)
    }

    pub fn scopes(&self, reversed: bool) -> impl Iterator<Item = &MirScope> {
        let mut iter = self.stack.iter();
        std::iter::from_fn(move || {
            if reversed {
                iter.next_back()
            } else {
                iter.next()
            }
        })
    }

    pub fn scopes_mut(&mut self, reversed: bool) -> impl Iterator<Item = &mut MirScope> {
        let mut iter = self.stack.iter_mut();
        std::iter::from_fn(move || {
            if reversed {
                iter.next_back()
            } else {
                iter.next()
            }
        })
    }

    pub fn push_breakable(&mut self, scope: BreakableScope) {
        self.breakable_scopes.push(scope);
    }

    pub fn pop_breakable(&mut self) -> Option<BreakableScope> {
        self.breakable_scopes.pop()
    }

    /// The index of the innermost breakable scope of `scope`.
    pub fn breakable_scope_index(&self, scope: &Scope) -> Option<usize> {
        self.breakable_scopes
            .iter()
            .rposition(|it| it.scope == *scope)
    }

    pub fn breakable_scope(&self, index: usize) -> Option<&BreakableScope> {
        self.breakable_scopes.get(index)
    }

    pub fn breakable_scope_mut(&mut self, index: usize) -> Option<&mut BreakableScope> {
        self.breakable_scopes.get_mut(index)
    }

    pub fn reversed_breakable_scopes(&self) -> impl Iterator<Item = &BreakableScope> {
        self.breakable_scopes.iter().rev()
    }

    pub fn reversed_breakable_scopes_mut(&mut self) -> impl Iterator<Item = &mut BreakableScope> {
        self.breakable_scopes.iter_mut().rev()
    }
}
