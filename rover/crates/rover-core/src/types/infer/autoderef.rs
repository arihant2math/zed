//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/infer/Autoderef.kt

use rover_db::RoverDb;
use rustc_hash::FxHashSet;

use crate::resolve::{ImplLookup, KnownItems};
use crate::types::infer::fulfillment::Obligation;
use crate::types::infer::type_inference::{Adjustment, RsInferenceContext};
use crate::types::ty::Ty;

/// The sequence of types obtained by repeatedly dereferencing a type: the type itself, then
/// the result of a builtin or overloaded (`Deref`) dereference, and so on. An array is
/// "dereferenced" to a slice. The sequence stops on a type that can't be dereferenced, on a
/// type seen before, or after `DEFAULT_RECURSION_LIMIT` steps.
pub struct Autoderef<'a, 'db> {
    lookup: &'a ImplLookup<'db>,
    ctx: &'a RsInferenceContext<'db>,
    visited_tys: FxHashSet<Ty>,
    steps: Vec<AutoderefStep>,
    obligations: Vec<Obligation>,
    /// The next type to yield; `None` when the sequence is over.
    next: Option<Ty>,
    /// The number of types yielded so far.
    count: usize,
}

impl<'a, 'db> Autoderef<'a, 'db> {
    pub fn new(
        lookup: &'a ImplLookup<'db>,
        ctx: &'a RsInferenceContext<'db>,
        base_ty: Ty,
    ) -> Autoderef<'a, 'db> {
        todo!()
    }

    /// The type that follows `from` in the sequence, recording the step and the obligations of
    /// an overloaded dereference.
    fn deref_step(&mut self, from: &Ty) -> Option<Ty> {
        todo!()
    }

    pub fn steps(&self) -> Vec<AutoderefStep> {
        self.steps.clone()
    }

    pub fn obligations(&self) -> Vec<Obligation> {
        self.obligations.clone()
    }

    pub fn step_count(&self) -> usize {
        self.steps.len()
    }
}

impl Iterator for Autoderef<'_, '_> {
    type Item = Ty;

    fn next(&mut self) -> Option<Ty> {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AutoderefStep {
    pub from: Ty,
    pub to: Ty,
}

impl AutoderefStep {
    pub fn new(from: Ty, to: Ty) -> AutoderefStep {
        AutoderefStep { from, to }
    }

    pub fn get_kind(&self, db: &RoverDb, items: &KnownItems) -> AutoderefKind {
        todo!()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AutoderefKind {
    Builtin,
    Overloaded,
    ArrayToSlice,
}

pub trait AutoderefExt {
    /// The [`AdjustmentKind::Deref`](crate::types::infer::AdjustmentKind::Deref) adjustments of
    /// the steps; array-to-slice steps have no adjustment.
    fn to_adjustments(&self, db: &RoverDb, items: &KnownItems) -> Vec<Adjustment>;
}

impl AutoderefExt for [AutoderefStep] {
    fn to_adjustments(&self, db: &RoverDb, items: &KnownItems) -> Vec<Adjustment> {
        todo!()
    }
}
