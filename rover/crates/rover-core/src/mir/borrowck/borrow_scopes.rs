//! Non-lexical scopes of borrows.
//!
//! A borrow is in scope while some local that may hold the created reference is live, i.e. may
//! still be used. The locals that may hold a reference are found by following the data flow from
//! the place the reference was assigned to: assignments whose right-hand side mentions such a
//! local and calls taking such a local as an argument propagate the reference to their
//! destination, unless the type of the destination can't contain references.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::mir::dataflow::framework::{BitSet, BorrowData, BorrowSet};
use crate::mir::schemas::impls::{MirBasicBlockImpl, MirBodyImpl};
use crate::mir::schemas::{
    MirBasicBlock, MirBody, MirLocation, MirOperand, MirPlace, MirProjectionElem, MirRvalue,
    MirStatement, MirStatementKind, MirTerminator, MirTerminatorKind,
};
use crate::types::ty::{Ty, TyKind};

/// The locations where borrows go out of scope, the input of the
/// [`Borrows`](crate::mir::dataflow::impls::Borrows) analysis.
#[allow(clippy::mutable_key_type)]
pub fn borrows_out_of_scope_at_location(
    body: &MirBodyImpl,
    borrow_set: &BorrowSet,
) -> FxHashMap<MirLocation, Vec<Arc<BorrowData>>> {
    let mut result: FxHashMap<MirLocation, Vec<Arc<BorrowData>>> = FxHashMap::default();
    if borrow_set.size() == 0 {
        return result;
    }
    let cfg = Cfg::new(body);
    let liveness = Liveness::compute(&cfg, body.local_decls().len());
    let flows = ReferenceFlows::collect(&cfg);

    for borrow in borrow_set {
        let holders = flows.holders_of(borrow.assigned_place.local.index);
        let is_live = |block: usize, statement: usize| {
            let live = &liveness.live_in[block][statement];
            holders.iter().any(|&local| live.get(local))
        };

        let start = &borrow.reserve_location;
        let mut stack = vec![(start.block.index(), start.statement_index + 1)];
        let mut visited = FxHashSet::default();
        while let Some((block, first_statement)) = stack.pop() {
            let terminator_index = cfg.statements[block].len();
            let out_of_scope =
                (first_statement..=terminator_index).find(|&statement| !is_live(block, statement));
            if let Some(statement) = out_of_scope {
                result
                    .entry(MirLocation::new(cfg.blocks[block].clone(), statement))
                    .or_default()
                    .push(borrow.clone());
                continue;
            }
            for successor in cfg.terminators[block].successors() {
                if visited.insert(successor.index()) {
                    stack.push((successor.index(), 0));
                }
            }
        }
    }
    result
}

struct Cfg {
    blocks: Vec<MirBasicBlockImpl>,
    statements: Vec<Vec<MirStatement>>,
    terminators: Vec<MirTerminator>,
}

impl Cfg {
    fn new(body: &MirBodyImpl) -> Cfg {
        let blocks = body.basic_blocks().to_vec();
        let statements = blocks.iter().map(MirBasicBlock::statements).collect();
        let terminators = blocks.iter().map(MirBasicBlock::terminator).collect();
        Cfg {
            blocks,
            statements,
            terminators,
        }
    }
}

/// The locals that may be used later at each location (before the statement or terminator).
struct Liveness {
    live_in: Vec<Vec<BitSet>>,
}

impl Liveness {
    fn compute(cfg: &Cfg, local_count: usize) -> Liveness {
        let mut live_in: Vec<Vec<BitSet>> = cfg
            .statements
            .iter()
            .map(|statements| vec![BitSet::new(local_count); statements.len() + 1])
            .collect();
        let mut changed = true;
        while changed {
            changed = false;
            for block in (0..cfg.blocks.len()).rev() {
                let mut live = BitSet::new(local_count);
                for successor in cfg.terminators[block].successors() {
                    live.or(&live_in[successor.index()][0]);
                }
                let terminator_index = cfg.statements[block].len();
                terminator_transfer(&cfg.terminators[block], &mut live);
                changed |= update(&mut live_in[block][terminator_index], &live);
                for (index, statement) in cfg.statements[block].iter().enumerate().rev() {
                    statement_transfer(statement, &mut live);
                    changed |= update(&mut live_in[block][index], &live);
                }
            }
        }
        Liveness { live_in }
    }
}

fn update(target: &mut BitSet, value: &BitSet) -> bool {
    if target == value {
        return false;
    }
    *target = value.clone();
    true
}

fn statement_transfer(statement: &MirStatement, live: &mut BitSet) {
    match &statement.kind {
        MirStatementKind::Assign { place, rvalue } => {
            assign_place(place, live);
            rvalue_locals(rvalue, &mut |local| live.set(local));
        }
        MirStatementKind::FakeRead { place, .. } => {
            place_locals(place, &mut |local| live.set(local));
        }
        MirStatementKind::StorageLive { local } | MirStatementKind::StorageDead { local } => {
            live.clear(local.index)
        }
    }
}

fn terminator_transfer(terminator: &MirTerminator, live: &mut BitSet) {
    match &terminator.kind {
        MirTerminatorKind::Call {
            callee,
            args,
            destination,
            ..
        } => {
            assign_place(destination, live);
            for operand in std::iter::once(callee).chain(args) {
                operand_locals(operand, &mut |local| live.set(local));
            }
        }
        MirTerminatorKind::SwitchInt { discriminant, .. } => {
            operand_locals(discriminant, &mut |local| live.set(local));
        }
        MirTerminatorKind::Assert { cond, .. } => {
            operand_locals(cond, &mut |local| live.set(local));
        }
        // Dropping a value doesn't use the references it holds unless it has a destructor
        // accessing them, which is not tracked.
        MirTerminatorKind::Drop { .. }
        | MirTerminatorKind::Return
        | MirTerminatorKind::Resume
        | MirTerminatorKind::Goto { .. }
        | MirTerminatorKind::FalseEdge { .. }
        | MirTerminatorKind::FalseUnwind { .. }
        | MirTerminatorKind::Unreachable => {}
    }
    if matches!(terminator.kind, MirTerminatorKind::Return) {
        live.set(0);
    }
}

/// An assignment to a whole local kills it, an assignment to a part of it uses it.
fn assign_place(place: &MirPlace, live: &mut BitSet) {
    if place.projections.is_empty() {
        live.clear(place.local.index);
    } else {
        place_locals(place, &mut |local| live.set(local));
    }
}

fn place_locals(place: &MirPlace, f: &mut impl FnMut(usize)) {
    f(place.local.index);
    for projection in &place.projections {
        if let MirProjectionElem::Index(local) = projection {
            f(local.index);
        }
    }
}

fn operand_locals(operand: &MirOperand, f: &mut impl FnMut(usize)) {
    match operand {
        MirOperand::Copy(place) | MirOperand::Move(place) => place_locals(place, f),
        MirOperand::Constant(_) => {}
    }
}

fn rvalue_locals(rvalue: &MirRvalue, f: &mut impl FnMut(usize)) {
    match rvalue {
        MirRvalue::Use(operand)
        | MirRvalue::UnaryOpUse { operand, .. }
        | MirRvalue::Repeat { operand, .. }
        | MirRvalue::Cast { operand, .. } => operand_locals(operand, f),
        MirRvalue::BinaryOpUse { left, right, .. }
        | MirRvalue::CheckedBinaryOpUse { left, right, .. } => {
            operand_locals(left, f);
            operand_locals(right, f);
        }
        MirRvalue::Aggregate { operands, .. } => {
            for operand in operands {
                operand_locals(operand, f);
            }
        }
        MirRvalue::Ref { place, .. } | MirRvalue::Len(place) | MirRvalue::Discriminant(place) => {
            place_locals(place, f)
        }
        MirRvalue::NullaryOpUse
        | MirRvalue::ThreadLocalRef
        | MirRvalue::AddressOf
        | MirRvalue::CopyForDeref => {}
    }
}

/// The flows of references between locals: `edges[a]` are the locals a reference held by `a`
/// may be copied into.
struct ReferenceFlows {
    edges: Vec<FxHashSet<usize>>,
}

impl ReferenceFlows {
    fn collect(cfg: &Cfg) -> ReferenceFlows {
        let mut flows = ReferenceFlows { edges: Vec::new() };
        for statement in cfg.statements.iter().flatten() {
            let MirStatementKind::Assign { place, rvalue } = &statement.kind else {
                continue;
            };
            if matches!(rvalue, MirRvalue::Len(_) | MirRvalue::Discriminant(_))
                || !may_hold_reference(&place.local.ty)
            {
                continue;
            }
            rvalue_locals(rvalue, &mut |local| flows.add(local, place.local.index));
        }
        for terminator in &cfg.terminators {
            let MirTerminatorKind::Call {
                callee,
                args,
                destination,
                ..
            } = &terminator.kind
            else {
                continue;
            };
            if !may_hold_reference(&destination.local.ty) {
                continue;
            }
            for operand in std::iter::once(callee).chain(args) {
                operand_locals(operand, &mut |local| {
                    flows.add(local, destination.local.index)
                });
            }
        }
        flows
    }

    fn add(&mut self, from: usize, to: usize) {
        if from == to {
            return;
        }
        if self.edges.len() <= from {
            self.edges.resize_with(from + 1, FxHashSet::default);
        }
        self.edges[from].insert(to);
    }

    /// The locals a reference assigned to `local` may end up in, including `local` itself.
    fn holders_of(&self, local: usize) -> Vec<usize> {
        let mut holders = vec![local];
        let mut visited: FxHashSet<usize> = FxHashSet::from_iter([local]);
        let mut index = 0;
        while let Some(&current) = holders.get(index) {
            index += 1;
            for &next in self.edges.get(current).into_iter().flatten() {
                if visited.insert(next) {
                    holders.push(next);
                }
            }
        }
        holders
    }
}

/// Whether a value of `ty` may hold a reference to a local of the body. Types that are not
/// known well enough are assumed not to, which can hide errors but avoids false ones.
fn may_hold_reference(ty: &Ty) -> bool {
    match ty.kind() {
        TyKind::Reference(_)
        | TyKind::Closure(_)
        | TyKind::TraitObject(_)
        | TyKind::Anon(_)
        | TyKind::Projection(_) => true,
        TyKind::Adt(adt) => {
            !adt.region_arguments.is_empty() || adt.type_arguments.iter().any(may_hold_reference)
        }
        TyKind::Tuple(tuple) => tuple.types.iter().any(may_hold_reference),
        TyKind::Array(array) => may_hold_reference(&array.base),
        TyKind::Slice(slice) => may_hold_reference(&slice.element_type),
        TyKind::Unknown
        | TyKind::Never
        | TyKind::Unit(_)
        | TyKind::Bool(_)
        | TyKind::Char(_)
        | TyKind::Str(_)
        | TyKind::Integer(..)
        | TyKind::Float(..)
        | TyKind::Pointer(_)
        | TyKind::FunctionDef(_)
        | TyKind::FunctionPointer(_)
        | TyKind::TypeParameter(_)
        | TyKind::Infer(_)
        | TyKind::FreshInfer(_)
        | TyKind::Placeholder(_) => false,
    }
}
