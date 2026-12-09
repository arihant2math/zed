//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/infer/Autoderef.kt

use std::mem;

use rover_db::RoverDb;
use rustc_hash::FxHashSet;

use crate::resolve::{DEFAULT_RECURSION_LIMIT, ImplLookup, KnownItems};
use crate::types::infer::fulfillment::{FulfillmentContext, Obligation};
use crate::types::infer::type_inference::{Adjustment, AdjustmentKind, RsInferenceContext};
use crate::types::ty::{Mutability, Ty, TyKind, TySlice};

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
    cursor: Cursor,
    /// The number of types yielded so far.
    count: usize,
}

enum Cursor {
    /// Nothing has been yielded yet; the type is the first one to yield.
    Start(Ty),
    /// The type was the last one yielded; its dereference is computed on demand.
    After(Ty),
    Done,
}

impl<'a, 'db> Autoderef<'a, 'db> {
    pub fn new(
        lookup: &'a ImplLookup<'db>,
        ctx: &'a RsInferenceContext<'db>,
        base_ty: Ty,
    ) -> Autoderef<'a, 'db> {
        Autoderef {
            lookup,
            ctx,
            visited_tys: FxHashSet::default(),
            steps: Vec::new(),
            obligations: Vec::new(),
            cursor: Cursor::Start(ctx.resolve_type_vars_if_possible(&base_ty)),
            count: 0,
        }
    }

    /// The type that follows `from` in the sequence, recording the step and the obligations of
    /// an overloaded dereference.
    fn deref_step(&mut self, from: &Ty) -> Option<Ty> {
        if !self.visited_tys.insert(from.clone()) {
            return None;
        }
        let deref = self.lookup.deref(from);
        if let Some(deref) = &deref
            && !deref.obligations.is_empty()
        {
            let fulfillment = FulfillmentContext::new(false);
            fulfillment.register_predicate_obligations(self.ctx, deref.obligations.clone());
            fulfillment.select_where_possible(self.ctx, self.lookup);
            self.obligations.extend(
                fulfillment
                    .pending_obligations()
                    .into_iter()
                    .map(|it| it.obligation),
            );
        }
        let to = match deref {
            Some(deref) => Some(
                self.ctx
                    .resolve_type_vars_with_obligations(self.lookup, &deref.value),
            ),
            None => match from.kind() {
                TyKind::Array(array) => Some(Ty::from(TySlice::new(array.base.clone()))),
                _ => None,
            },
        };
        if let Some(to) = &to {
            self.steps
                .push(AutoderefStep::new(from.clone(), to.clone()));
        }
        to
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
        if self.count >= DEFAULT_RECURSION_LIMIT {
            return None;
        }
        let item = match mem::replace(&mut self.cursor, Cursor::Done) {
            Cursor::Start(ty) => ty,
            Cursor::After(from) => self.deref_step(&from)?,
            Cursor::Done => return None,
        };
        self.count += 1;
        self.cursor = Cursor::After(item.clone());
        Some(item)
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
        match (self.from.kind(), self.to.kind()) {
            (TyKind::Reference(_) | TyKind::Pointer(_), _) => AutoderefKind::Builtin,
            (TyKind::Adt(adt), _) if items.box_(db).as_ref() == Some(&adt.item) => {
                AutoderefKind::Builtin
            }
            (TyKind::Array(_), TyKind::Slice(_)) => AutoderefKind::ArrayToSlice,
            _ => AutoderefKind::Overloaded,
        }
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
        self.iter()
            .filter_map(|step| {
                let overloaded = match step.get_kind(db, items) {
                    AutoderefKind::Builtin => None,
                    AutoderefKind::Overloaded => Some(Mutability::Immutable),
                    AutoderefKind::ArrayToSlice => return None,
                };
                Some(Adjustment {
                    target: step.to.clone(),
                    kind: AdjustmentKind::Deref { overloaded },
                })
            })
            .collect()
    }
}
