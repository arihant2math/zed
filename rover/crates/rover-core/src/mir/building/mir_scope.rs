//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/building/MirScope.kt

use crate::mir::building::{Drop, DropNode};
use crate::mir::schemas::MirSourceScope;
use crate::types::regions::Scope;

#[derive(Debug, Clone)]
pub struct MirScope {
    pub source_scope: MirSourceScope,
    pub region_scope: Scope,
    drops: Vec<Drop>,
    cached_unwind_drop: Option<DropNode>,
}

impl MirScope {
    pub fn new(source_scope: MirSourceScope, region_scope: Scope) -> MirScope {
        MirScope {
            source_scope,
            region_scope,
            drops: Vec::new(),
            cached_unwind_drop: None,
        }
    }

    pub fn cached_unwind_drop(&self) -> Option<DropNode> {
        self.cached_unwind_drop
    }

    pub fn set_cached_unwind_drop(&mut self, drop_node: DropNode) {
        self.cached_unwind_drop = Some(drop_node);
    }

    pub fn reversed_drops(&self) -> impl Iterator<Item = &Drop> {
        self.drops.iter().rev()
    }

    pub fn drops(&self) -> impl Iterator<Item = &Drop> {
        self.drops.iter()
    }

    pub fn add_drop(&mut self, drop: Drop) {
        self.drops.push(drop);
    }

    pub fn invalidate_caches(&mut self) {
        self.cached_unwind_drop = None;
    }
}
