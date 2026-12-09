//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/infer/Fulfillment.kt

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::resolve::ImplLookup;
use crate::types::infer::type_inference::{RsInferenceContext, TyWithObligations};
use crate::types::trait_ref::TraitRef;
use crate::types::ty::{
    Ty, TyKind, TyProjection, TypeFoldable, TypeFolder, TypeVisitable, TypeVisitor,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Predicate {
    /// `where T : Bar<A,B,C>`
    Trait {
        trait_: TraitRef,
        constness: BoundConstness,
    },
    /// `where <T as TraitRef>::Name == X`
    Projection { projection_ty: TyProjection, ty: Ty },
    /// `where T1 == T2`
    Equate { ty1: Ty, ty2: Ty },
}

impl Predicate {
    /// `where T : Bar<A,B,C>` with [`BoundConstness::NotConst`].
    pub fn trait_(trait_: TraitRef) -> Predicate {
        Predicate::Trait {
            trait_,
            constness: BoundConstness::NotConst,
        }
    }
}

impl fmt::Display for Predicate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        todo!()
    }
}

/// Folds a projection as a type: the folder sees the projection itself. If the folder replaces
/// the projection with a type that is not a projection, the components are folded instead.
fn fold_projection<F: TypeFolder>(projection_ty: &TyProjection, folder: &mut F) -> TyProjection {
    match Ty::from(projection_ty.clone()).fold_with(folder).kind() {
        TyKind::Projection(it) => it.clone(),
        _ => TyProjection {
            type_: projection_ty.type_.fold_with(folder),
            trait_: projection_ty.trait_.fold_with(folder),
            target: projection_ty.target.fold_with(folder),
        },
    }
}

impl TypeVisitable for Predicate {
    fn super_visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        match self {
            Predicate::Trait { trait_, .. } => trait_.visit_with(visitor),
            Predicate::Projection { projection_ty, ty } => {
                Ty::from(projection_ty.clone()).visit_with(visitor) || ty.visit_with(visitor)
            }
            Predicate::Equate { ty1, ty2 } => ty1.visit_with(visitor) || ty2.visit_with(visitor),
        }
    }
}

impl TypeFoldable for Predicate {
    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> Predicate {
        match self {
            Predicate::Trait { trait_, constness } => Predicate::Trait {
                trait_: trait_.fold_with(folder),
                constness: *constness,
            },
            Predicate::Projection { projection_ty, ty } => Predicate::Projection {
                projection_ty: fold_projection(projection_ty, folder),
                ty: ty.fold_with(folder),
            },
            Predicate::Equate { ty1, ty2 } => Predicate::Equate {
                ty1: ty1.fold_with(folder),
                ty2: ty2.fold_with(folder),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BoundConstness {
    /// `T: Trait`
    #[default]
    NotConst,
    /// `T: ~const Trait`
    ///
    /// Requires resolving to const only when we are in a const context.
    ConstIfConst,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Obligation {
    pub recursion_depth: usize,
    pub predicate: Predicate,
}

impl Obligation {
    pub fn new(recursion_depth: usize, predicate: Predicate) -> Obligation {
        Obligation {
            recursion_depth,
            predicate,
        }
    }

    pub fn from_predicate(predicate: Predicate) -> Obligation {
        Obligation::new(0, predicate)
    }
}

impl TypeVisitable for Obligation {
    fn super_visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        self.predicate.visit_with(visitor)
    }
}

impl TypeFoldable for Obligation {
    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> Obligation {
        Obligation {
            recursion_depth: self.recursion_depth,
            predicate: self.predicate.fold_with(folder),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PendingPredicateObligation {
    pub obligation: Obligation,
    pub stalled_on: Vec<Ty>,
}

impl PendingPredicateObligation {
    pub fn new(obligation: Obligation) -> PendingPredicateObligation {
        PendingPredicateObligation {
            obligation,
            stalled_on: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeState {
    /// Obligations for which selection had not yet returned a non-ambiguous result.
    Pending,
    /// This obligation was selected successfully, but may or may not have subobligations.
    Success,
    /// This obligation was resolved to an error. Error nodes are removed from the vector by the
    /// compression step.
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProcessObligationsResult {
    pub has_errors: bool,
    pub stalled: bool,
}

/// A node of an [`ObligationForest`]. Nodes are shared with the trace
/// ([`ObligationForest::roots`] and [`ObligationForest::parent_to_children`]), which outlives
/// their removal from the forest; `id` identifies the node in the trace.
#[derive(Debug)]
pub struct ObligationForestNode {
    pub id: usize,
    pub obligation: RefCell<PendingPredicateObligation>,
    pub state: Cell<NodeState>,
}

impl ObligationForestNode {
    pub fn new(id: usize, obligation: PendingPredicateObligation) -> ObligationForestNode {
        ObligationForestNode {
            id,
            obligation: RefCell::new(obligation),
            state: Cell::new(NodeState::Pending),
        }
    }
}

/// [`ObligationForest`] is a mutable collection of obligations. It's caller's responsibility to
/// add new obligations via [`ObligationForest::register_obligation_at`] and to remove satisfied
/// obligations as a side effect of [`ObligationForest::process_obligations`].
pub struct ObligationForest {
    trace_obligations: bool,
    nodes: Vec<Rc<ObligationForestNode>>,
    done_cache: FxHashSet<Predicate>,
    next_node_id: usize,
    /// Filled only if `trace_obligations` is `true`.
    pub roots: Vec<Rc<ObligationForestNode>>,
    /// Filled only if `trace_obligations` is `true`; keyed by [`ObligationForestNode::id`].
    pub parent_to_children: FxHashMap<usize, Vec<Rc<ObligationForestNode>>>,
}

impl ObligationForest {
    pub fn new(trace_obligations: bool) -> ObligationForest {
        ObligationForest {
            trace_obligations,
            nodes: Vec::new(),
            done_cache: FxHashSet::default(),
            next_node_id: 0,
            roots: Vec::new(),
            parent_to_children: FxHashMap::default(),
        }
    }

    pub fn pending_obligations(&self) -> impl Iterator<Item = PendingPredicateObligation> + '_ {
        self.nodes
            .iter()
            .filter(|it| it.state.get() == NodeState::Pending)
            .map(|it| it.obligation.borrow().clone())
    }

    pub fn register_obligation_at(
        &mut self,
        obligation: PendingPredicateObligation,
        parent: Option<&Rc<ObligationForestNode>>,
    ) {
        todo!()
    }

    pub fn process_obligations(
        &mut self,
        processor: impl FnMut(&mut PendingPredicateObligation) -> ProcessPredicateResult,
        break_on_first_error: bool,
    ) -> ProcessObligationsResult {
        todo!()
    }
}

/// Collects obligations and selects them with the [`ImplLookup`] of the inference context.
///
/// The context the obligations belong to is passed to the methods: the context of a type
/// inference owns its own fulfillment context ([`RsInferenceContext::fulfill`]).
pub struct FulfillmentContext {
    obligations: RefCell<ObligationForest>,
}

impl FulfillmentContext {
    pub fn new(trace_obligations: bool) -> FulfillmentContext {
        FulfillmentContext {
            obligations: RefCell::new(ObligationForest::new(trace_obligations)),
        }
    }

    pub fn pending_obligations(&self) -> Vec<PendingPredicateObligation> {
        self.obligations.borrow().pending_obligations().collect()
    }

    /// Non-empty only if `trace_obligations` is `true`.
    pub fn root_nodes(&self) -> Vec<Rc<ObligationForestNode>> {
        self.obligations.borrow().roots.clone()
    }

    /// Non-empty only if `trace_obligations` is `true`.
    pub fn parent_to_children(&self) -> FxHashMap<usize, Vec<Rc<ObligationForestNode>>> {
        self.obligations.borrow().parent_to_children.clone()
    }

    pub fn register_predicate_obligation(
        &self,
        ctx: &RsInferenceContext<'_>,
        obligation: Obligation,
    ) {
        todo!()
    }

    pub fn register_predicate_obligations(
        &self,
        ctx: &RsInferenceContext<'_>,
        obligations: Vec<Obligation>,
    ) {
        for obligation in obligations {
            self.register_predicate_obligation(ctx, obligation);
        }
    }

    pub fn select_where_possible<'db>(
        &self,
        ctx: &RsInferenceContext<'db>,
        lookup: &ImplLookup<'db>,
    ) {
        todo!()
    }

    pub fn select_until_error<'db>(
        &self,
        ctx: &RsInferenceContext<'db>,
        lookup: &ImplLookup<'db>,
    ) -> bool {
        todo!()
    }

    fn process_predicate<'db>(
        ctx: &RsInferenceContext<'db>,
        lookup: &ImplLookup<'db>,
        pending_obligation: &mut PendingPredicateObligation,
    ) -> ProcessPredicateResult {
        todo!()
    }

    /// Registers the obligations of `ty` and returns its value.
    pub fn register<T>(&self, ctx: &RsInferenceContext<'_>, ty: TyWithObligations<T>) -> T {
        self.register_predicate_obligations(ctx, ty.obligations);
        ty.value
    }

    fn trait_ref_type_vars(ctx: &RsInferenceContext<'_>, ref_: &TraitRef) -> Vec<Ty> {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ProcessPredicateResult {
    Err,
    NoChanges,
    Ok(Vec<PendingPredicateObligation>),
}
