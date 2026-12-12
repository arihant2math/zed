//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/impls/MirBasicBlockImpl.kt

use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use parking_lot::Mutex;

use crate::mir::schemas::impls::MirSwitchTargetsImpl;
use crate::mir::schemas::{
    FakeReadCause, MirAssertKind, MirBasicBlock, MirConstant, MirLocal, MirOperand, MirPlace,
    MirRvalue, MirSourceInfo, MirStatement, MirStatementKind, MirSwitchTargets, MirTerminator,
    MirTerminatorKind,
};
use crate::mir::with_index::WithIndex;

/// A basic block under construction. Blocks are referenced from terminators by identity,
/// so a `MirBasicBlockImpl` is a cheap shared handle: clones alias the same block and
/// equality and hashing are by identity, not by contents.
#[derive(Clone)]
pub struct MirBasicBlockImpl(Arc<MirBasicBlockData>);

struct MirBasicBlockData {
    index: usize,
    unwind: bool,
    state: Mutex<MirBasicBlockState>,
}

struct MirBasicBlockState {
    statements: Vec<MirStatement>,
    /// `None` until a terminator is specified, which reads as `MirTerminator::dummy()`.
    terminator: Option<MirTerminator<MirBasicBlockImpl>>,
    /// Sometimes it is needed to specify terminator source later than
    /// actual terminator appears, in these cases this property comes in play.
    /// In compiler this is done be specifying some dummy terminator and
    /// later changing its kind.
    terminator_source: Option<MirSourceInfo>,
}

impl MirBasicBlockImpl {
    pub fn new(
        index: usize,
        unwind: bool,
        statements: Vec<MirStatement>,
        terminator: Option<MirTerminator<MirBasicBlockImpl>>,
    ) -> Self {
        Self(Arc::new(MirBasicBlockData {
            index,
            unwind,
            state: Mutex::new(MirBasicBlockState {
                statements,
                terminator,
                terminator_source: None,
            }),
        }))
    }

    pub fn new_default(index: usize, unwind: bool) -> Self {
        Self::new(index, unwind, Vec::new(), None)
    }

    pub fn index(&self) -> usize {
        self.0.index
    }

    pub fn unwind(&self) -> bool {
        self.0.unwind
    }

    pub fn statements(&self) -> Vec<MirStatement> {
        self.0.state.lock().statements.clone()
    }

    pub fn terminator(&self) -> MirTerminator<MirBasicBlockImpl> {
        self.0
            .state
            .lock()
            .terminator
            .clone()
            .unwrap_or_else(MirTerminator::dummy)
    }

    pub fn set_terminator(&self, terminator: MirTerminator<MirBasicBlockImpl>) {
        self.0.state.lock().terminator = Some(terminator);
    }

    pub fn set_terminator_source(&self, source: MirSourceInfo) {
        self.0.state.lock().terminator_source = Some(source);
    }

    pub fn push_assign(
        &self,
        place: MirPlace,
        rvalue: MirRvalue,
        source: MirSourceInfo,
    ) -> MirBasicBlockImpl {
        self.push(MirStatement {
            source,
            kind: MirStatementKind::Assign { place, rvalue },
        })
    }

    pub fn push_assign_constant(
        &self,
        place: MirPlace,
        constant: MirConstant,
        source: MirSourceInfo,
    ) -> MirBasicBlockImpl {
        self.push_assign(
            place,
            MirRvalue::Use(MirOperand::Constant(constant)),
            source,
        )
    }

    pub fn push_storage_live(&self, local: MirLocal, source: MirSourceInfo) -> MirBasicBlockImpl {
        self.push(MirStatement {
            source,
            kind: MirStatementKind::StorageLive { local },
        })
    }

    pub fn push_storage_dead(&self, local: MirLocal, source: MirSourceInfo) -> MirBasicBlockImpl {
        self.push(MirStatement {
            source,
            kind: MirStatementKind::StorageDead { local },
        })
    }

    pub fn push_fake_read(
        &self,
        cause: FakeReadCause,
        place: MirPlace,
        source: MirSourceInfo,
    ) -> MirBasicBlockImpl {
        self.push(MirStatement {
            source,
            kind: MirStatementKind::FakeRead { cause, place },
        })
    }

    pub fn terminate_with_return(&self, source: Option<MirSourceInfo>) {
        self.terminate_with(MirTerminatorKind::Return, source);
    }

    pub fn terminate_with_assert(
        &self,
        cond: MirOperand,
        expected: bool,
        block: MirBasicBlockImpl,
        source: Option<MirSourceInfo>,
        msg: MirAssertKind,
    ) {
        self.terminate_with(
            MirTerminatorKind::Assert {
                cond,
                expected,
                target: block,
                msg,
                unwind: None,
            },
            source,
        );
    }

    pub fn terminate_with_goto(&self, target: MirBasicBlockImpl, source: Option<MirSourceInfo>) {
        self.terminate_with(MirTerminatorKind::Goto { target }, source);
    }

    pub fn terminate_with_switch_int(
        &self,
        discriminant: MirOperand,
        targets: Arc<dyn MirSwitchTargets<MirBasicBlockImpl>>,
        source: Option<MirSourceInfo>,
    ) {
        self.terminate_with(
            MirTerminatorKind::SwitchInt {
                discriminant,
                targets,
            },
            source,
        );
    }

    pub fn terminate_with_if(
        &self,
        cond: MirOperand,
        then_block: MirBasicBlockImpl,
        else_block: MirBasicBlockImpl,
        source: Option<MirSourceInfo>,
    ) {
        let targets = MirSwitchTargetsImpl::if_(0, else_block, then_block);
        let source = self.get_terminator_source(source);
        self.terminate_with_switch_int(cond, Arc::new(targets), Some(source));
    }

    pub fn terminate_with_false_unwind(
        &self,
        real_target: MirBasicBlockImpl,
        unwind: Option<MirBasicBlockImpl>,
        source: Option<MirSourceInfo>,
    ) {
        self.terminate_with(
            MirTerminatorKind::FalseUnwind {
                real_target,
                unwind,
            },
            source,
        );
    }

    /// Creates a false edge to `imaginary_target` and a real edge to `real_target`.
    /// If `imaginary_target` is `None`, or is the same as the real target,
    /// a `Goto` is generated instead to simplify the generated MIR.
    pub fn terminate_with_false_edges(
        &self,
        real_target: MirBasicBlockImpl,
        imaginary_target: Option<MirBasicBlockImpl>,
        source: Option<MirSourceInfo>,
    ) {
        match imaginary_target {
            Some(imaginary_target) if imaginary_target != real_target => self.terminate_with(
                MirTerminatorKind::FalseEdge {
                    real_target,
                    imaginary_target: Some(imaginary_target),
                },
                source,
            ),
            _ => self.terminate_with_goto(real_target, source),
        }
    }

    pub fn terminate_with_unreachable(&self, source: Option<MirSourceInfo>) {
        self.terminate_with(MirTerminatorKind::Unreachable, source);
    }

    pub fn terminate_with_resume(&self, source: Option<MirSourceInfo>) {
        self.terminate_with(MirTerminatorKind::Resume, source);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn terminate_with_call(
        &self,
        callee: MirOperand,
        args: Vec<MirOperand>,
        destination: MirPlace,
        target: Option<MirBasicBlockImpl>,
        unwind: Option<MirBasicBlockImpl>,
        from_call: bool,
        source: Option<MirSourceInfo>,
    ) {
        self.terminate_with(
            MirTerminatorKind::Call {
                callee,
                args,
                destination,
                target,
                unwind,
                from_call,
            },
            source,
        );
    }

    pub fn terminate_with_drop(
        &self,
        place: MirPlace,
        target: MirBasicBlockImpl,
        unwind: Option<MirBasicBlockImpl>,
        source: Option<MirSourceInfo>,
    ) {
        self.terminate_with(
            MirTerminatorKind::Drop {
                place,
                target,
                unwind,
            },
            source,
        );
    }

    pub fn unwind_terminator_to(&self, block: MirBasicBlockImpl) {
        let mut state = self.0.state.lock();
        let Some(terminator) = state.terminator.as_mut() else {
            tracing::error!("Terminator is expected to be specified by this moment");
            return;
        };
        match &mut terminator.kind {
            MirTerminatorKind::Assert { unwind, .. }
            | MirTerminatorKind::FalseUnwind { unwind, .. }
            | MirTerminatorKind::Call { unwind, .. }
            | MirTerminatorKind::Drop { unwind, .. } => *unwind = Some(block),
            _ => tracing::error!("Terminator is not unwindable"),
        }
    }

    fn terminate_with(
        &self,
        kind: MirTerminatorKind<MirBasicBlockImpl>,
        source: Option<MirSourceInfo>,
    ) {
        let source = self.get_terminator_source(source);
        self.set_terminator(MirTerminator { source, kind });
    }

    fn get_terminator_source(&self, source: Option<MirSourceInfo>) -> MirSourceInfo {
        let terminator_source = self.0.state.lock().terminator_source.clone();
        debug_assert!(
            source.is_none() != terminator_source.is_none(),
            "{}",
            if source.is_some() {
                "Source can't be specified when terminator source is specified"
            } else {
                "Source must be specified if terminator source is not specified"
            }
        );
        source.or(terminator_source).unwrap_or_else(|| {
            tracing::error!("Source must be specified if terminator source is not specified");
            MirSourceInfo::fake()
        })
    }

    fn push(&self, statement: MirStatement) -> MirBasicBlockImpl {
        self.0.state.lock().statements.push(statement);
        self.clone()
    }
}

impl MirBasicBlock for MirBasicBlockImpl {
    fn statements(&self) -> Vec<MirStatement> {
        MirBasicBlockImpl::statements(self)
    }

    fn terminator(&self) -> MirTerminator<MirBasicBlockImpl> {
        MirBasicBlockImpl::terminator(self)
    }

    fn unwind(&self) -> bool {
        self.0.unwind
    }
}

impl WithIndex for MirBasicBlockImpl {
    fn index(&self) -> usize {
        self.0.index
    }
}

impl PartialEq for MirBasicBlockImpl {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for MirBasicBlockImpl {}

impl Hash for MirBasicBlockImpl {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.0).hash(state);
    }
}

impl fmt::Debug for MirBasicBlockImpl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MirBasicBlockImpl")
            .field("index", &self.0.index)
            .field("unwind", &self.0.unwind)
            .finish_non_exhaustive()
    }
}
