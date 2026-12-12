//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/liveness/Liveness.kt

use std::sync::Arc;

use indexmap::{IndexMap, IndexSet};
use rover_db::{Relocate, RoverDb, TreeRelocation};
use rover_syntax::generated::nodes::{RsBlock, RsExpr, RsPat, RsPatBinding, RsValueParameter};
use rustc_hash::FxHashMap;

use crate::dfa::{
    BitwiseOperator, Categorization, Cmt, ConsumeMode, ControlFlowGraph, DataFlowContext,
    DataFlowOperator, Delegate, ExprUseWalker, FlowDirection, KillFrom, MatchMode,
    MemoryCategorizationContext, MutateMode,
};
use crate::psi::element::{
    AnyRsElement, AnyRsInferenceContextOwner, FromPsiNode, PsiElement, PsiNode,
};
use crate::psi::ext::RsInferenceContextOwnerExt;
use crate::resolve::ImplLookup;
use crate::types::infer::RsInferenceResult;
use crate::types::{ExtensionsRsExprExt, ExtensionsRsInferenceContextOwnerExt};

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

impl Relocate for Liveness {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<Liveness> {
        Some(Liveness {
            dead_declarations: self
                .dead_declarations
                .iter()
                .map(|dead| {
                    Some(DeadDeclaration {
                        binding: dead.binding.relocate(relocation)?,
                        kind: dead.kind,
                    })
                })
                .collect::<Option<_>>()?,
            last_usages: self.last_usages.relocate(relocation)?,
        })
    }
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
        self.dead_declarations
            .push(DeadDeclaration { binding, kind });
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
        let liveness_data = GatherLivenessContext::new(&self).gather();
        let cfg = self.cfg.clone();
        let mut flowed_liveness = FlowedLivenessData::build_for(&mut self, liveness_data, &cfg);
        flowed_liveness.collect_dead_declarations();
        flowed_liveness.collect_last_usages();
        Liveness {
            dead_declarations: self.dead_declarations,
            last_usages: self.last_usages,
        }
    }

    pub fn build_for(
        db: &'db RoverDb,
        owner: &AnyRsInferenceContextOwner,
    ) -> Option<LivenessContext<'db>> {
        let body = owner.body(db)?.cast::<PsiNode<RsBlock>>()?;
        let cfg = owner.control_flow_graph(db)?;
        Some(LivenessContext::new(
            db,
            owner.self_inference_result(db),
            body,
            cfg,
        ))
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
        for usage_path in &self.liveness_data.paths {
            let UsagePath::Base(base) = usage_path else {
                continue;
            };
            let declaration = AnyRsElement::from(base.declaration.clone());
            if self.is_dead_on_entry(usage_path, &declaration) {
                let kind = usage_path.declaration_kind(self.ctx.db);
                self.ctx
                    .register_dead_declaration(base.declaration.clone(), kind);
            }
        }
    }

    pub fn collect_last_usages(&mut self) {
        for usage in &self.liveness_data.usages {
            if self.is_dead_on_entry(&usage.path, &usage.element) {
                self.ctx
                    .register_last_usage(usage.path.declaration().clone(), usage.element.clone());
            }
        }
    }

    fn is_dead_on_entry(&self, usage_path: &UsagePath, element: &AnyRsElement) -> bool {
        let mut is_dead = true;
        self.dfcx_live_paths.each_bit_on_entry(element, |index| {
            let path = &self.liveness_data.paths[index];
            // declaration/assignment of `a`, use of `a`
            if usage_path == path {
                is_dead = false;
            } else {
                // declaration/assignment of `a`, use of `a.b.c`
                let is_each_extension_dead = self
                    .liveness_data
                    .each_base_path(path, |it| it != usage_path);
                if !is_each_extension_dead {
                    is_dead = false;
                }
            }
            is_dead
        })
    }

    pub fn build_for(
        ctx: &'a mut LivenessContext<'db>,
        liveness_data: LivenessData,
        cfg: &ControlFlowGraph,
    ) -> FlowedLivenessData<'a, 'db> {
        debug_assert!(std::ptr::eq(&*ctx.cfg, cfg));
        let mut dfcx_live_paths = DataFlowContext::new(
            ctx.db,
            ctx.cfg.clone(),
            LiveDataFlowOperator,
            liveness_data.paths.len(),
            FlowDirection::Backward,
        );
        liveness_data.add_gen_kills(&mut dfcx_live_paths);
        dfcx_live_paths.propagate();
        FlowedLivenessData::new(ctx, liveness_data, dfcx_live_paths)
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

    pub fn gather(mut self) -> LivenessData {
        let ctx = self.ctx;
        let mc = MemoryCategorizationContext::new(&ctx.impl_lookup, &*ctx.inference);
        ExprUseWalker::new(&mut self, mc).consume_body(&ctx.body);
        self.liveness_data
    }
}

impl Delegate for GatherLivenessContext<'_, '_> {
    fn consume(&mut self, element: &AnyRsElement, cmt: &Cmt, _mode: ConsumeMode) {
        self.liveness_data.add_usage(self.ctx.db, element, cmt);
    }

    fn matched_pat(&mut self, _pat: &PsiNode<RsPat>, _cmt: &Cmt, _mode: MatchMode) {}

    fn consume_pat(&mut self, pat: &PsiNode<RsPat>, cmt: &Cmt, _mode: ConsumeMode) {
        let db = self.ctx.db;
        for binding in pat.descendants_of_type::<PsiNode<RsPatBinding>>(db) {
            self.liveness_data.add_declaration(&binding);
        }
        let element = AnyRsElement::from_psi_node(pat.upcast())
            .expect("invariant: every pattern is an AnyRsElement");
        self.liveness_data.add_usage(db, &element, cmt);
    }

    fn consumes_non_consuming_pats(&self) -> bool {
        true
    }

    fn declaration_without_init(&mut self, binding: &PsiNode<RsPatBinding>) {
        self.liveness_data.add_declaration(binding);
    }

    fn mutate(&mut self, assignment_element: &AnyRsElement, assignee_cmt: &Cmt, mode: MutateMode) {
        if mode == MutateMode::WriteAndRead {
            self.liveness_data
                .add_usage(self.ctx.db, assignment_element, assignee_cmt);
        }
    }

    fn use_element(&mut self, element: &AnyRsElement, cmt: &Cmt) {
        self.liveness_data.add_usage(self.ctx.db, element, cmt);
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
        if self
            .base()
            .declaration
            .ancestor_or_self::<PsiNode<RsValueParameter>>(db)
            .is_some()
        {
            DeclarationKind::Parameter
        } else {
            DeclarationKind::Variable
        }
    }

    pub fn compute_for(db: &RoverDb, cmt: &Cmt) -> Option<UsagePath> {
        match cmt.category.as_ref()? {
            Categorization::Rvalue { .. } => {
                let expr = cmt.element.cast::<PsiNode<RsExpr>>()?;
                let declaration = expr.declaration(db)?.cast::<PsiNode<RsPatBinding>>()?;
                Some(UsagePath::Base(UsagePathBase { declaration }))
            }
            Categorization::Local { declaration } => {
                let declaration = declaration.cast::<PsiNode<RsPatBinding>>()?;
                Some(UsagePath::Base(UsagePathBase { declaration }))
            }
            category @ Categorization::Deref { .. } => {
                let base_cmt = category.unwrap_derefs()?;
                UsagePath::compute_for(db, &base_cmt)
            }
            Categorization::Interior(interior) => {
                let parent = UsagePath::compute_for(db, &interior.cmt)?;
                Some(UsagePath::Extend(Box::new(parent)))
            }
            _ => None,
        }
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
        for usage in &self.usages {
            let bit = *self
                .path_to_index
                .get(&usage.path)
                .expect("invariant: usage paths are registered in path_to_index");
            dfcx_liveness.add_gen(&usage.element, bit);
        }
        for declaration in &self.declarations {
            let bit = *self
                .path_to_index
                .get(&UsagePath::Base(declaration.path.clone()))
                .expect("invariant: declaration paths are registered in path_to_index");
            dfcx_liveness.add_kill(KillFrom::ScopeEnd, &declaration.element, bit);
        }
    }

    pub fn add_usage(&mut self, db: &RoverDb, element: &AnyRsElement, cmt: &Cmt) {
        let Some(usage_path) = UsagePath::compute_for(db, cmt) else {
            return;
        };
        if !self.path_to_index.contains_key(&usage_path) {
            return;
        }
        self.usages.insert(Usage {
            path: usage_path,
            element: element.clone(),
        });
    }

    pub fn add_declaration(&mut self, element: &PsiNode<RsPatBinding>) {
        let usage_path = UsagePathBase {
            declaration: element.clone(),
        };
        self.add_usage_path(UsagePath::Base(usage_path.clone()));
        self.declarations.insert(Declaration::new(usage_path));
    }
}
