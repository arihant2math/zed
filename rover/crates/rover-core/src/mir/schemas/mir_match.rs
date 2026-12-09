//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirMatch.kt

use crate::mir::building::PlaceBuilder;
use crate::mir::schemas::impls::MirBasicBlockImpl;
use crate::mir::schemas::{MirPlace, MirSpan};
use crate::thir::{LocalVar, ThirBindingMode, ThirExpr, ThirPat};
use crate::types::regions::Scope;

#[derive(Debug, Clone)]
pub struct MirArm {
    pub pattern: ThirPat,
    pub guard: Option<ThirExpr>,
    pub body: ThirExpr,
    pub scope: Scope,
    pub span: MirSpan,
}

impl MirArm {
    pub fn new(
        pattern: ThirPat,
        guard: Option<ThirExpr>,
        body: ThirExpr,
        scope: Scope,
        span: MirSpan,
    ) -> MirArm {
        MirArm {
            pattern,
            guard,
            body,
            scope,
            span,
        }
    }
}

#[derive(Debug, Clone)]
pub struct MirCandidate {
    pub span: MirSpan,
    pub has_guard: bool,
    pub match_pairs: Vec<MirMatchPair>,
    pub bindings: Vec<MirBinding>,
    pub subcandidates: Vec<MirCandidate>,
    pub otherwise_block: Option<MirBasicBlockImpl>,
    pub pre_binding_block: Option<MirBasicBlockImpl>,
    pub next_candidate_pre_binding_block: Option<MirBasicBlockImpl>,
}

impl MirCandidate {
    pub fn new(place: PlaceBuilder, pattern: ThirPat, has_guard: bool) -> MirCandidate {
        MirCandidate {
            span: pattern.source.clone(),
            has_guard,
            match_pairs: vec![MirMatchPair::new(place, pattern)],
            bindings: Vec::new(),
            subcandidates: Vec::new(),
            otherwise_block: None,
            pre_binding_block: None,
            next_candidate_pre_binding_block: None,
        }
    }

    pub fn visit_leaves(&mut self, mut callback: impl FnMut(&mut MirCandidate)) {
        self.visit_leaves_with(&mut callback);
    }

    fn visit_leaves_with(&mut self, callback: &mut dyn FnMut(&mut MirCandidate)) {
        if self.subcandidates.is_empty() {
            callback(self);
        } else {
            for subcandidate in &mut self.subcandidates {
                subcandidate.visit_leaves_with(callback);
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct MirMatchPair {
    /// This place...
    pub place: PlaceBuilder,
    /// ... must match this pattern.
    pub pattern: ThirPat,
}

impl MirMatchPair {
    pub fn new(place: PlaceBuilder, pattern: ThirPat) -> MirMatchPair {
        MirMatchPair { place, pattern }
    }
}

#[derive(Debug, Clone)]
pub struct MirBinding {
    pub span: MirSpan,
    pub source: MirPlace,
    pub variable: LocalVar,
    pub binding_mode: ThirBindingMode,
}

impl MirBinding {
    pub fn new(
        span: MirSpan,
        source: MirPlace,
        variable: LocalVar,
        binding_mode: ThirBindingMode,
    ) -> MirBinding {
        MirBinding {
            span,
            source,
            variable,
            binding_mode,
        }
    }
}
