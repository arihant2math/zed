//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/infer/Fulfillment.kt

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use rover_base::cancel::check_canceled_current;

use crate::resolve::{ImplLookup, SelectionResult};
use crate::types::infer::fold::FoldExt;
use crate::types::infer::type_inference::{RsInferenceContext, TyWithObligations};
use crate::types::trait_ref::TraitRef;
use crate::types::ty::{
    Ty, TyInfer, TyKind, TyProjection, TypeFoldable, TypeFolder, TypeVisitable, TypeVisitor,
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
        match self {
            Predicate::Trait { trait_, .. } => write!(f, "{trait_:?}"),
            Predicate::Projection { projection_ty, ty } => {
                write!(f, "{projection_ty:?} == {ty:?}")
            }
            Predicate::Equate { ty1, ty2 } => write!(f, "{ty1:?} == {ty2:?}"),
        }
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
        if !self
            .done_cache
            .insert(obligation.obligation.predicate.clone())
        {
            return;
        }
        let node = Rc::new(ObligationForestNode::new(self.next_node_id, obligation));
        self.next_node_id += 1;
        self.nodes.push(Rc::clone(&node));

        if self.trace_obligations {
            match parent {
                None => self.roots.push(node),
                Some(parent) => self
                    .parent_to_children
                    .entry(parent.id)
                    .or_default()
                    .push(node),
            }
        }
    }

    /// Processes the pending obligations once. With `break_on_first_error` the obligations a
    /// node produces are processed right after it, depth first like rustc's evaluation, so that
    /// a failing obligation ends the processing before the nested obligations of its siblings
    /// are expanded. Otherwise they are left for the next call.
    pub fn process_obligations(
        &mut self,
        mut processor: impl FnMut(&mut PendingPredicateObligation) -> ProcessPredicateResult,
        break_on_first_error: bool,
    ) -> ProcessObligationsResult {
        let mut has_errors = false;
        let mut stalled = true;
        let mut stack = Vec::new();
        for index in 0..self.nodes.len() {
            stack.push(index);
            while let Some(index) = stack.pop() {
                check_canceled_current();
                let node = Rc::clone(&self.nodes[index]);
                if node.state.get() != NodeState::Pending {
                    continue;
                }

                let result = processor(&mut node.obligation.borrow_mut());
                match result {
                    ProcessPredicateResult::NoChanges => {}
                    ProcessPredicateResult::Ok(children) => {
                        stalled = false;
                        node.state.set(NodeState::Success);
                        let first_child = self.nodes.len();
                        for child in children {
                            self.register_obligation_at(child, Some(&node));
                        }
                        if break_on_first_error {
                            stack.extend((first_child..self.nodes.len()).rev());
                        }
                    }
                    ProcessPredicateResult::Err => {
                        has_errors = true;
                        stalled = false;
                        node.state.set(NodeState::Error);
                        if break_on_first_error {
                            return ProcessObligationsResult {
                                has_errors,
                                stalled,
                            };
                        }
                    }
                }
            }
        }

        if !stalled {
            self.nodes.retain(|it| it.state.get() == NodeState::Pending);
        }

        ProcessObligationsResult {
            has_errors,
            stalled,
        }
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
        let obligation =
            PendingPredicateObligation::new(ctx.resolve_type_vars_if_possible(&obligation));
        self.obligations
            .borrow_mut()
            .register_obligation_at(obligation, None);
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
        let mut obligations = self.obligations.borrow_mut();
        while !obligations
            .process_obligations(|it| Self::process_predicate(ctx, lookup, it), false)
            .stalled
        {}
    }

    pub fn select_until_error<'db>(
        &self,
        ctx: &RsInferenceContext<'db>,
        lookup: &ImplLookup<'db>,
    ) -> bool {
        let mut obligations = self.obligations.borrow_mut();
        loop {
            let res = obligations
                .process_obligations(|it| Self::process_predicate(ctx, lookup, it), true);
            if res.has_errors {
                return false;
            }
            if res.stalled {
                return true;
            }
        }
    }

    fn process_predicate<'db>(
        ctx: &RsInferenceContext<'db>,
        lookup: &ImplLookup<'db>,
        pending_obligation: &mut PendingPredicateObligation,
    ) -> ProcessPredicateResult {
        if !pending_obligation.stalled_on.is_empty() {
            let nothing_changed = pending_obligation
                .stalled_on
                .iter()
                .all(|it| ctx.shallow_resolve(it) == *it);
            if nothing_changed {
                return ProcessPredicateResult::NoChanges;
            }
            pending_obligation.stalled_on = Vec::new();
        }

        let obligation = &mut pending_obligation.obligation;
        obligation.predicate = ctx.resolve_type_vars_if_possible(&obligation.predicate);
        let recursion_depth = obligation.recursion_depth;

        match &obligation.predicate {
            Predicate::Trait { trait_, constness } => {
                if matches!(trait_.self_ty.kind(), TyKind::Infer(TyInfer::TyVar(_))) {
                    return ProcessPredicateResult::NoChanges;
                }

                match lookup.select_with_constness(trait_, *constness, recursion_depth) {
                    SelectionResult::Err => ProcessPredicateResult::Err,
                    SelectionResult::Ambiguous(_) => {
                        pending_obligation.stalled_on = Self::trait_ref_type_vars(ctx, trait_);
                        ProcessPredicateResult::NoChanges
                    }
                    SelectionResult::Ok(selection) => ProcessPredicateResult::Ok(
                        selection
                            .nested_obligations
                            .into_iter()
                            .map(PendingPredicateObligation::new)
                            .collect(),
                    ),
                }
            }
            Predicate::Equate { ty1, ty2 } => {
                let _ = ctx.combine_types(ty1, ty2);
                ProcessPredicateResult::Ok(Vec::new())
            }
            Predicate::Projection { projection_ty, ty } => {
                if matches!(projection_ty.type_.kind(), TyKind::Infer(TyInfer::TyVar(_))) {
                    return ProcessPredicateResult::NoChanges;
                }
                match ctx.opt_normalize_projection_type(lookup, projection_ty, recursion_depth) {
                    None => {
                        pending_obligation.stalled_on =
                            Self::trait_ref_type_vars(ctx, &projection_ty.trait_ref());
                        ProcessPredicateResult::NoChanges
                    }
                    Some(result) => {
                        if ctx.combine_types(ty, &result.value).is_ok() {
                            ProcessPredicateResult::Ok(
                                result
                                    .obligations
                                    .into_iter()
                                    .map(PendingPredicateObligation::new)
                                    .collect(),
                            )
                        } else {
                            ProcessPredicateResult::Err
                        }
                    }
                }
            }
        }
    }

    /// Registers the obligations of `ty` and returns its value.
    pub fn register<T>(&self, ctx: &RsInferenceContext<'_>, ty: TyWithObligations<T>) -> T {
        self.register_predicate_obligations(ctx, ty.obligations);
        ty.value
    }

    fn trait_ref_type_vars(ctx: &RsInferenceContext<'_>, ref_: &TraitRef) -> Vec<Ty> {
        ctx.resolve_type_vars_if_possible(ref_)
            .collect_infer_tys()
            .into_iter()
            .map(Ty::from)
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ProcessPredicateResult {
    Err,
    NoChanges,
    Ok(Vec<PendingPredicateObligation>),
}
