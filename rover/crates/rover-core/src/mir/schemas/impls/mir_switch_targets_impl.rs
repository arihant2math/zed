//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/impls/MirSwitchTargetsImpl.kt

use crate::mir::schemas::{MirBasicBlock, MirSwitchTargets};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MirSwitchTargetsImpl<BB> {
    pub values: Vec<i64>,
    pub targets: Vec<BB>,
}

impl<BB> MirSwitchTargetsImpl<BB> {
    pub fn new(values_and_targets: Vec<(i64, BB)>, otherwise: BB) -> Self {
        let (values, mut targets): (Vec<_>, Vec<_>) = values_and_targets.into_iter().unzip();
        targets.push(otherwise);
        Self { values, targets }
    }

    pub fn if_(value: i64, then_block: BB, else_block: BB) -> Self {
        Self {
            values: vec![value],
            targets: vec![then_block, else_block],
        }
    }
}

impl<BB: MirBasicBlock> MirSwitchTargets<BB> for MirSwitchTargetsImpl<BB> {
    fn values(&self) -> &[i64] {
        &self.values
    }

    fn targets(&self) -> &[BB] {
        &self.targets
    }
}
