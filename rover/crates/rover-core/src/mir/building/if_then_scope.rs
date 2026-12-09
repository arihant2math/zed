//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/building/IfThenScope.kt

use crate::mir::building::DropTree;
use crate::types::regions::Scope;

#[derive(Debug, Clone)]
pub struct IfThenScope {
    pub scope: Scope,
    pub else_drops: DropTree,
}

impl IfThenScope {
    pub fn new(scope: Scope, else_drops: DropTree) -> IfThenScope {
        IfThenScope { scope, else_drops }
    }
}
