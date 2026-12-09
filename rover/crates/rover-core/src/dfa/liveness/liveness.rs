//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/liveness/Liveness.kt

use std::sync::Arc;

use indexmap::{IndexMap, IndexSet};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBlock, RsPat, RsPatBinding};
use rustc_hash::FxHashMap;

use crate::dfa::{
    BitwiseOperator, Categorization, Cmt, ConsumeMode, ControlFlowGraph, DataFlowContext,
    DataFlowOperator, Delegate, ExprUseWalker, FlowDirection, KillFrom,
    MemoryCategorizationContext, MatchMode, MutateMode,
};
use crate::psi::element::{AnyRsElement, AnyRsInferenceContextOwner, PsiElement, PsiNode};
use crate::resolve::ImplLookup;
use crate::types::infer::RsInferenceResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeclarationKind {
    Parameter,
    Variable,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeadDeclaration {
    pub binding: PsiNode<RsPatBinding>,
    pub kind: DeclarationKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Liveness {
    pub dead_declarations: Vec<DeadDeclaration>,
    /// For each local binding, `last_usages` provides the locations after which the binding
    /// is certainly not accessed during any execution flow of the program.
    pub last_usages: IndexMap<PsiNode<RsPatBinding>, Vec<AnyRsElement>>,
}

pub struct LivenessContext<'db> {
    pub db: &'db RoverDb,
    pub inference: Arc<RsInferenceResult>,
    pub body: PsiNode<RsBlock>,
    pub cfg: Arc<ControlFlowGraph>,
    pub impl_lookup: ImplLookup<'db>,
    dead_declarations: Vec<DeadDeclaration>,
    last_usages: IndexMap<PsiNode<RsPatBinding>, Vec<AnyRsElement>>,
}

impl<'db> LivenessContext<'db> {
    fn new(
        db: &'db RoverDb,
        inference: Arc<RsInferenceResult>,
        body: PsiNode<RsBlock>,
        cfg: Arc<ControlFlowGraph>,
    ) -> LivenessContext<'db> {
        let impl_lookup = ImplLookup::relative_to(db, &body);
        LivenessContext {
            db,
            inference,
            body,
            cfg,
            impl_lookup,
            dead_declarations: Vec::new(),
            last_usages: IndexMap::new(),
        }
    }

    pub fn register_dead_declaration(
        &mut self,
        binding: PsiNode<RsPatBinding>,
        kind: DeclarationKind,
    ) {
        self.dead_declarations.push(DeadDeclaration { binding, kind });
    }

    pub fn register_last_usage(
        &mut self,
        binding: PsiNode<RsPatBinding>,
        usage_element: AnyRsElement,
    ) {
        self.last_usages
            .entry(binding)
            .or_default()
            .push(usage_element);
    }

    pub fn check(mut self) -> Liveness {
        todo!()
    }

    pub fn build_for(
        db: &'db RoverDb,
        owner: &AnyRsInferenceContextOwner,
    ) -> Option<LivenessContext<'db>> {
        todo!()
    }
}

pub struct LiveDataFlowOperator;

impl BitwiseOperator for LiveDataFlowOperator {
    /// Liveness from both predecessors is in scope.
    fn join(&self, succ: i32, pred: i32) -> i32 {
        succ | pred
    }
}

impl DataFlowOperator for LiveDataFlowOperator {
    /// Dead by default.
    fn initial_value(&self) -> bool {
        false
    }
}

pub type LivenessDataFlow = DataFlowContext<LiveDataFlowOperator>;

pub struct FlowedLivenessData<'a, 'db> {
    ctx: &'a mut LivenessContext<'db>,
    liveness_data: LivenessData,
    dfcx_live_paths: LivenessDataFlow,
}

impl<'a, 'db> FlowedLivenessData<'a, 'db> {
    pub fn new(
        ctx: &'a mut LivenessContext<'db>,
        liveness_data: LivenessData,
        dfcx_live_paths: LivenessDataFlow,
    ) -> FlowedLivenessData<'a, 'db> {
        FlowedLivenessData {
            ctx,
            liveness_data,
            dfcx_live_paths,
        }
    }

    pub fn collect_dead_declarations(&mut self) {
        todo!()
    }

    pub fn collect_last_usages(&mut self) {
        todo!()
    }

    fn is_dead_on_entry(&self, usage_path: &UsagePath, element: &AnyRsElement) -> bool {
        todo!()
    }

    pub fn build_for(
        ctx: &'a mut LivenessContext<'db>,
        liveness_data: LivenessData,
        cfg: &ControlFlowGraph,
    ) -> FlowedLivenessData<'a, 'db> {
        todo!()
    }
}

pub struct GatherLivenessContext<'a, 'db> {
    ctx: &'a LivenessContext<'db>,
    liveness_data: LivenessData,
}

impl<'a, 'db> GatherLivenessContext<'a, 'db> {
    pub fn new(ctx: &'a LivenessContext<'db>) -> GatherLivenessContext<'a, 'db> {
        GatherLivenessContext {
            ctx,
            liveness_data: LivenessData::new(),
        }
    }

    pub fn gather(self) -> LivenessData {
        todo!()
    }
}

impl Delegate for GatherLivenessContext<'_, '_> {
    fn consume(&mut self, element: &AnyRsElement, cmt: &Cmt, mode: ConsumeMode) {
        todo!()
    }

    fn matched_pat(&mut self, pat: &PsiNode<RsPat>, cmt: &Cmt, mode: MatchMode) {}

    fn consume_pat(&mut self, pat: &PsiNode<RsPat>, cmt: &Cmt, mode: ConsumeMode) {
        todo!()
    }

    fn declaration_without_init(&mut self, binding: &PsiNode<RsPatBinding>) {
        self.liveness_data.add_declaration(binding);
    }

    fn mutate(&mut self, assignment_element: &AnyRsElement, assignee_cmt: &Cmt, mode: MutateMode) {
        todo!()
    }

    fn use_element(&mut self, element: &AnyRsElement, cmt: &Cmt) {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UsagePathBase {
    pub declaration: PsiNode<RsPatBinding>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum UsagePath {
    Base(UsagePathBase),
    Extend(Box<UsagePath>),
}

impl UsagePath {
    pub fn declaration(&self) -> &PsiNode<RsPatBinding> {
        match self {
            UsagePath::Base(base) => &base.declaration,
            UsagePath::Extend(parent) => parent.declaration(),
        }
    }

    fn base(&self) -> &UsagePathBase {
        match self {
            UsagePath::Base(base) => base,
            UsagePath::Extend(parent) => parent.base(),
        }
    }

    pub fn declaration_kind(&self, db: &RoverDb) -> DeclarationKind {
        todo!()
    }

    pub fn compute_for(db: &RoverDb, cmt: &Cmt) -> Option<UsagePath> {
        todo!()
    }

    pub fn render(&self, db: &RoverDb) -> String {
        match self {
            UsagePath::Base(base) => base.render(db),
            UsagePath::Extend(parent) => format!("Extend({})", parent.render(db)),
        }
    }
}

impl UsagePathBase {
    pub fn render(&self, db: &RoverDb) -> String {
        self.declaration.text(db)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Usage {
    pub path: UsagePath,
    pub element: AnyRsElement,
}

impl Usage {
    pub fn render(&self, db: &RoverDb) -> String {
        format!("Usage({})", self.path.render(db))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Declaration {
    pub path: UsagePathBase,
    pub element: AnyRsElement,
}

impl Declaration {
    pub fn new(path: UsagePathBase) -> Declaration {
        let element = AnyRsElement::from(path.declaration.clone());
        Declaration { path, element }
    }

    pub fn render(&self, db: &RoverDb) -> String {
        format!("Declaration({})", self.path.render(db))
    }
}

#[derive(Debug, Clone, Default)]
pub struct LivenessData {
    pub usages: IndexSet<Usage>,
    pub declarations: IndexSet<Declaration>,
    pub paths: Vec<UsagePath>,
    path_to_index: FxHashMap<UsagePath, usize>,
}

impl LivenessData {
    pub fn new() -> LivenessData {
        LivenessData::default()
    }

    fn add_usage_path(&mut self, usage_path: UsagePath) {
        if !self.path_to_index.contains_key(&usage_path) {
            let index = self.paths.len();
            self.paths.push(usage_path.clone());
            self.path_to_index.insert(usage_path, index);
        }
    }

    pub fn each_base_path(
        &self,
        usage_path: &UsagePath,
        mut predicate: impl FnMut(&UsagePath) -> bool,
    ) -> bool {
        let mut path = usage_path;
        loop {
            if !predicate(path) {
                return false;
            }
            match path {
                UsagePath::Base(_) => return true,
                UsagePath::Extend(parent) => path = parent,
            }
        }
    }

    pub fn add_gen_kills(&self, dfcx_liveness: &mut LivenessDataFlow) {
        todo!()
    }

    pub fn add_usage(&mut self, db: &RoverDb, element: &AnyRsElement, cmt: &Cmt) {
        todo!()
    }

    pub fn add_declaration(&mut self, element: &PsiNode<RsPatBinding>) {
        let usage_path = UsagePathBase {
            declaration: element.clone(),
        };
        self.add_usage_path(UsagePath::Base(usage_path.clone()));
        self.declarations.insert(Declaration::new(usage_path));
    }
}
