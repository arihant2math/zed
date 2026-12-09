//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/building/BreakableScope.kt

use crate::mir::building::DropTree;
use crate::mir::schemas::MirPlace;
use crate::types::regions::Scope;

#[derive(Debug, Clone)]
pub struct BreakableScope {
    pub scope: Scope,
    pub break_destination: MirPlace,
    pub break_drops: DropTree,
    pub continue_drops: Option<DropTree>,
}

impl BreakableScope {
    pub fn new(
        scope: Scope,
        break_destination: MirPlace,
        break_drops: DropTree,
        continue_drops: Option<DropTree>,
    ) -> BreakableScope {
        BreakableScope {
            scope,
            break_destination,
            break_drops,
            continue_drops,
        }
    }
}
