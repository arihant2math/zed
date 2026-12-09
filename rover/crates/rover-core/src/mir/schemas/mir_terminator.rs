//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirTerminator.kt

use std::sync::Arc;

use crate::mir::schemas::impls::MirBasicBlockImpl;
use crate::mir::schemas::{MirAssertKind, MirOperand, MirPlace, MirSourceInfo, MirSwitchTargets};

#[derive(Debug, Clone)]
pub struct MirTerminator<BB = MirBasicBlockImpl> {
    pub source: MirSourceInfo,
    pub kind: MirTerminatorKind<BB>,
}

#[derive(Debug, Clone)]
pub enum MirTerminatorKind<BB> {
    Return,
    Resume,
    Assert {
        cond: MirOperand,
        expected: bool,
        target: BB,
        msg: MirAssertKind,
        unwind: Option<BB>,
    },
    Goto {
        target: BB,
    },
    SwitchInt {
        discriminant: MirOperand,
        targets: Arc<dyn MirSwitchTargets<BB>>,
    },
    FalseEdge {
        real_target: BB,
        imaginary_target: Option<BB>,
    },
    FalseUnwind {
        real_target: BB,
        unwind: Option<BB>,
    },
    Unreachable,
    Call {
        callee: MirOperand,
        args: Vec<MirOperand>,
        destination: MirPlace,
        target: Option<BB>,
        unwind: Option<BB>,
        from_call: bool,
    },
    Drop {
        place: MirPlace,
        target: BB,
        unwind: Option<BB>,
    },
}

impl<BB> MirTerminator<BB> {
    pub fn new(kind: MirTerminatorKind<BB>, source: MirSourceInfo) -> MirTerminator<BB> {
        MirTerminator { source, kind }
    }

    /// The placeholder terminator of a block whose terminator is not known yet.
    pub fn dummy() -> MirTerminator<BB> {
        MirTerminator::new(MirTerminatorKind::Resume, MirSourceInfo::fake())
    }

    pub fn is_dummy(&self) -> bool {
        matches!(self.kind, MirTerminatorKind::Resume) && self.source == MirSourceInfo::fake()
    }
}

impl<BB: Clone> MirTerminator<BB> {
    pub fn successors(&self) -> Vec<BB> {
        match &self.kind {
            MirTerminatorKind::Return
            | MirTerminatorKind::Resume
            | MirTerminatorKind::Unreachable => Vec::new(),
            MirTerminatorKind::Goto { target } => vec![target.clone()],
            MirTerminatorKind::SwitchInt { targets, .. } => targets.targets().to_vec(),
            MirTerminatorKind::Assert { target, unwind, .. }
            | MirTerminatorKind::Drop { target, unwind, .. } => {
                std::iter::once(target).chain(unwind).cloned().collect()
            }
            MirTerminatorKind::FalseUnwind {
                real_target,
                unwind,
            } => std::iter::once(real_target)
                .chain(unwind)
                .cloned()
                .collect(),
            MirTerminatorKind::Call { target, unwind, .. } => {
                target.iter().chain(unwind).cloned().collect()
            }
            MirTerminatorKind::FalseEdge {
                real_target,
                imaginary_target,
            } => std::iter::once(real_target)
                .chain(imaginary_target)
                .cloned()
                .collect(),
        }
    }
}
