//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/MirBuilder.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsConstant, RsFunction};
use rustc_hash::FxHashMap;
use thiserror::Error;

use crate::mir::building::{
    BasicBlocksBuilder, BlockAnd, BreakableTarget, DropKind, DropNode, DropTree, LocalsBuilder,
    MirScope, NeedsTemporary, PlaceBuilder, Scopes, SourceScopesBuilder,
};
use crate::mir::schemas::impls::{MirBasicBlockImpl, MirBodyImpl};
use crate::mir::schemas::{
    MirArm, MirAssertKind, MirBinding, MirCandidate, MirConstant, MirLocal, MirLocalForNode,
    MirMatchPair, MirOperand, MirPlace, MirRvalue, MirSourceInfo, MirSourceScope, MirSpan,
    MirVarDebugInfo,
};
use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::ext::BinaryOperator;
use crate::psi::rs_file::RsFile;
use crate::resolve::ImplLookup;
use crate::thir::{
    LocalVar, Thir, ThirBindingMode, ThirBlock, ThirExpr, ThirFieldPat, ThirParam, ThirPat,
};
use crate::types::regions::{Scope, ScopeTree};
use crate::types::ty::{Mutability, Ty};

/// The reason MIR could not be built for a body.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MirBuildError {
    /// The body contains a construct MIR building does not support yet.
    #[error("MIR building is not implemented for {0}")]
    NotImplemented(&'static str),
    /// The body or its THIR is malformed.
    #[error("{0}")]
    IllegalState(String),
}

pub type MirBuildResult<T> = Result<T, MirBuildError>;

/// Lowers the THIR of a function or a constant into MIR.
pub struct MirBuilder<'db> {
    db: &'db RoverDb,
    element: AnyRsElement,
    impl_lookup: ImplLookup<'db>,
    region_scope_tree: ScopeTree,
    check_overflow: bool,
    span: MirSpan,
    arg_count: usize,
    basic_blocks: BasicBlocksBuilder,
    scopes: Scopes,
    source_scopes: SourceScopesBuilder,
    local_decls: LocalsBuilder,
    var_debug_info: Vec<MirVarDebugInfo>,
    var_indices: FxHashMap<LocalVar, MirLocalForNode>,
    unit_temp: Option<MirPlace>,
}

impl<'db> MirBuilder<'db> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        db: &'db RoverDb,
        element: AnyRsElement,
        impl_lookup: ImplLookup<'db>,
        region_scope_tree: ScopeTree,
        check_overflow: bool,
        span: MirSpan,
        arg_count: usize,
        return_ty: Ty,
        return_span: MirSpan,
    ) -> MirBuilder<'db> {
        let source_scopes = SourceScopesBuilder::new(span.clone());
        let return_source = MirSourceInfo {
            span: return_span,
            scope: source_scopes.outermost().clone(),
        };
        MirBuilder {
            db,
            element,
            impl_lookup,
            region_scope_tree,
            check_overflow,
            span,
            arg_count,
            basic_blocks: BasicBlocksBuilder::default(),
            scopes: Scopes::new(),
            source_scopes,
            local_decls: LocalsBuilder::new(return_ty, return_source),
            var_debug_info: Vec::new(),
            var_indices: FxHashMap::default(),
            unit_temp: None,
        }
    }

    pub fn build_rs_file(db: &'db RoverDb, file: &RsFile) -> MirBuildResult<Vec<MirBodyImpl>> {
        todo!()
    }

    fn build_to_list(
        db: &'db RoverDb,
        bodies: &mut Vec<MirBodyImpl>,
        element: &AnyRsElement,
    ) -> MirBuildResult<()> {
        todo!()
    }

    pub fn build_rs_constant(
        db: &'db RoverDb,
        constant: &PsiNode<RsConstant>,
    ) -> MirBuildResult<MirBodyImpl> {
        todo!()
    }

    pub fn build_rs_function(
        db: &'db RoverDb,
        function: &PsiNode<RsFunction>,
    ) -> MirBuildResult<MirBodyImpl> {
        todo!()
    }

    fn unit_temp(&mut self) -> MirPlace {
        todo!()
    }

    pub fn build_function(
        mut self,
        thir: &Thir,
        body: &AnyRsElement,
    ) -> MirBuildResult<MirBodyImpl> {
        todo!()
    }

    pub fn build_constant(mut self, thir: &Thir) -> MirBuildResult<MirBodyImpl> {
        todo!()
    }

    fn finish(self) -> MirBodyImpl {
        todo!()
    }

    fn args_and_body(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        arguments: &[ThirParam],
        argument_scope: &Scope,
    ) -> MirBuildResult<BlockAnd<()>> {
        todo!()
    }

    fn build_drop_trees(&mut self) {
        todo!()
    }

    fn build_unwind_tree(&mut self) {
        todo!()
    }

    fn expr_into_place(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        place: &MirPlace,
    ) -> MirBuildResult<BlockAnd<()>> {
        todo!()
    }

    /// Adds a new temporary value of type `ty`.
    ///
    /// No cleanup is scheduled for this temporary: call `schedule_drop` once it is initialized.
    pub fn temp(&mut self, ty: &Ty, span: &MirSpan) -> MirPlace {
        todo!()
    }

    fn consume_by_copy_or_move(&self, place: MirPlace) -> MirOperand {
        todo!()
    }

    fn to_read_only_place(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<MirPlace>> {
        todo!()
    }

    fn to_place(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<MirPlace>> {
        todo!()
    }

    fn to_read_only_place_builder(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<PlaceBuilder>> {
        todo!()
    }

    fn to_place_builder(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<PlaceBuilder>> {
        todo!()
    }

    fn expr_to_place(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        mutability: Mutability,
        fake_borrow_temps: Option<&mut Vec<MirLocal>>,
    ) -> MirBuildResult<BlockAnd<PlaceBuilder>> {
        todo!()
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_index_expression(
        &mut self,
        block: MirBasicBlockImpl,
        base: &ThirExpr,
        index: &ThirExpr,
        mutability: Mutability,
        fake_borrow_temps: Option<&mut Vec<MirLocal>>,
        temp_lifetime: Option<&Scope>,
        span: &MirSpan,
        source_info: &MirSourceInfo,
    ) -> MirBuildResult<BlockAnd<PlaceBuilder>> {
        todo!()
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_let_expr(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        pat: &ThirPat,
        else_target: &Scope,
        source_scope: Option<&MirSourceScope>,
        span: &MirSpan,
        declare_bindings: bool,
    ) -> MirBuildResult<BlockAnd<()>> {
        todo!()
    }

    fn bounds_check(
        &mut self,
        block: MirBasicBlockImpl,
        slice: &PlaceBuilder,
        index: &MirLocal,
        span: &MirSpan,
        source_info: &MirSourceInfo,
    ) -> MirBasicBlockImpl {
        todo!()
    }

    fn add_fake_borrows_of_base(&self, base_place: &MirPlace) -> MirBuildResult<()> {
        todo!()
    }

    fn read_fake_borrows(
        &mut self,
        block: MirBasicBlockImpl,
        fake_borrow_temps: &[MirLocal],
        source_info: &MirSourceInfo,
    ) -> MirBasicBlockImpl {
        todo!()
    }

    fn then_else_break(
        &mut self,
        block: MirBasicBlockImpl,
        cond: &ThirExpr,
        temp_scope_override: Option<&Scope>,
        break_scope: &Scope,
        variable_source: &MirSourceInfo,
    ) -> MirBuildResult<BlockAnd<()>> {
        todo!()
    }

    fn break_for_else(
        &mut self,
        block: &MirBasicBlockImpl,
        break_scope: &Scope,
        source: &MirSourceInfo,
    ) -> MirBuildResult<()> {
        todo!()
    }

    fn match_expr(
        &mut self,
        block: MirBasicBlockImpl,
        destination: &MirPlace,
        span: &MirSpan,
        scrutinee: &ThirExpr,
        arms: &[MirArm],
    ) -> MirBuildResult<BlockAnd<()>> {
        todo!()
    }

    fn lower_scrutinee(
        &mut self,
        block: MirBasicBlockImpl,
        scrutinee: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<PlaceBuilder>> {
        todo!()
    }

    fn lower_match_tree(
        &mut self,
        block: MirBasicBlockImpl,
        scrutinee_span: &MirSpan,
        match_start_span: &MirSpan,
        match_has_guard: bool,
        candidates: &mut [MirCandidate],
    ) -> MirBuildResult<()> {
        todo!()
    }

    /// Lowers the bindings, guards and arm bodies of a `match` expression whose decision tree
    /// has already been created by `lower_match_tree`. `outer_source_info` is the source info
    /// of the whole match.
    fn lower_match_arms(
        &mut self,
        destination: &MirPlace,
        scrutinee_place_builder: &PlaceBuilder,
        scrutinee_span: &MirSpan,
        arm_candidates: &[(&MirArm, &MirCandidate)],
        outer_source_info: &MirSourceInfo,
    ) -> MirBuildResult<BlockAnd<()>> {
        todo!()
    }

    /// Binds the variables and ascribes types for a given `match` arm or `let` binding, checking
    /// the guard if there is one. `arm_match_scope` is `Some` if and only if this is called for
    /// a `match` arm.
    fn bind_pattern(
        &mut self,
        outer_source_info: &MirSourceInfo,
        candidate: &MirCandidate,
        scrutinee_span: &MirSpan,
        arm_match_scope: Option<(&MirArm, &Scope)>,
        storages_alive: bool,
    ) -> MirBuildResult<MirBasicBlockImpl> {
        todo!()
    }

    fn bind_and_guard_matched_candidate(
        &mut self,
        candidate: &MirCandidate,
        parent_bindings: &[MirBinding],
        scrutinee_span: &MirSpan,
        arm_match_scope: Option<(&MirArm, &Scope)>,
        schedule_drops: bool,
        storages_alive: bool,
    ) -> MirBuildResult<MirBasicBlockImpl> {
        todo!()
    }

    fn bind_matched_candidate_for_arm_body(
        &mut self,
        block: &MirBasicBlockImpl,
        schedule_drops: bool,
        bindings: &[MirBinding],
        storages_alive: bool,
    ) -> MirBuildResult<()> {
        todo!()
    }

    fn match_candidates(
        &mut self,
        span: &MirSpan,
        scrutinee_span: &MirSpan,
        start_block: MirBasicBlockImpl,
        otherwise_block: &mut Option<MirBasicBlockImpl>,
        candidates: &mut [&mut MirCandidate],
    ) -> MirBuildResult<()> {
        todo!()
    }

    fn simplify_candidate(&mut self, candidate: &mut MirCandidate) -> MirBuildResult<bool> {
        todo!()
    }

    fn simplify_match_pair(
        &mut self,
        match_pair: &MirMatchPair,
        candidate: &mut MirCandidate,
    ) -> MirBuildResult<bool> {
        todo!()
    }

    fn field_match_pairs(
        &self,
        place: &PlaceBuilder,
        subpatterns: &[ThirFieldPat],
    ) -> Vec<MirMatchPair> {
        todo!()
    }

    fn match_simplified_candidates(
        &mut self,
        span: &MirSpan,
        scrutinee_span: &MirSpan,
        start_block: MirBasicBlockImpl,
        otherwise_block: &mut Option<MirBasicBlockImpl>,
        candidates: &mut [&mut MirCandidate],
    ) -> MirBuildResult<()> {
        todo!()
    }

    fn select_matched_candidates(
        &mut self,
        matched_candidates: &mut [&mut MirCandidate],
        start_block: MirBasicBlockImpl,
    ) -> Option<MirBasicBlockImpl> {
        todo!()
    }

    fn test_candidates_with_or(
        &mut self,
        span: &MirSpan,
        scrutinee_span: &MirSpan,
        candidates: &mut [&mut MirCandidate],
        block: MirBasicBlockImpl,
        otherwise_block: &mut Option<MirBasicBlockImpl>,
    ) -> MirBuildResult<()> {
        todo!()
    }

    fn test_candidates(
        &mut self,
        span: &MirSpan,
        scrutinee_span: &MirSpan,
        candidates: &mut [&mut MirCandidate],
        block: MirBasicBlockImpl,
        otherwise_block: &mut Option<MirBasicBlockImpl>,
    ) -> MirBuildResult<()> {
        todo!()
    }

    fn ast_block_into_place(
        &mut self,
        block: MirBasicBlockImpl,
        ast_block: &ThirBlock,
        place: &MirPlace,
        span: &MirSpan,
    ) -> MirBuildResult<BlockAnd<()>> {
        todo!()
    }

    fn ast_block_stmts_into_place(
        &mut self,
        block: MirBasicBlockImpl,
        ast_block: &ThirBlock,
        place: &MirPlace,
        span: &MirSpan,
    ) -> MirBuildResult<BlockAnd<()>> {
        todo!()
    }

    fn expr_into_pattern(
        &mut self,
        block: MirBasicBlockImpl,
        pattern: &ThirPat,
        initializer: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<()>> {
        todo!()
    }

    fn schedule_drop_for_binding(
        &mut self,
        variable: &LocalVar,
        span: &MirSpan,
    ) -> MirBuildResult<()> {
        todo!()
    }

    fn storage_live_binding(
        &mut self,
        block: &MirBasicBlockImpl,
        variable: &LocalVar,
        source: &MirSpan,
        schedule_drop: bool,
    ) -> MirBuildResult<MirPlace> {
        todo!()
    }

    fn var_local(&self, variable: &LocalVar) -> MirBuildResult<MirLocal> {
        todo!()
    }

    fn declare_bindings(
        &mut self,
        visibility_scope: Option<MirSourceScope>,
        scope_source: &MirSpan,
        pattern: &ThirPat,
        guard: Option<&ThirExpr>,
        match_place: Option<(Option<MirPlace>, MirSpan)>,
    ) -> MirBuildResult<Option<MirSourceScope>> {
        todo!()
    }

    #[allow(clippy::too_many_arguments)]
    fn declare_binding(
        &mut self,
        source: &MirSourceInfo,
        visibility_scope: &MirSourceScope,
        mutability: Mutability,
        name: &str,
        mode: &ThirBindingMode,
        variable: &LocalVar,
        variable_ty: &Ty,
        match_place: Option<(Option<MirPlace>, MirSpan)>,
        pattern_source: &MirSpan,
    ) {
        todo!()
    }

    /// Visits all the primary bindings of a pattern, that is, the leftmost occurrence of each
    /// variable bound in it. A variable occurs more than once in an or-pattern.
    #[allow(clippy::type_complexity)]
    fn visit_primary_bindings(
        pattern: &ThirPat,
        action: &mut dyn FnMut(
            Mutability,
            &str,
            &ThirBindingMode,
            &LocalVar,
            &MirSpan,
            &Ty,
        ) -> MirBuildResult<()>,
    ) -> MirBuildResult<()> {
        todo!()
    }

    fn to_local_rvalue(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<MirRvalue>> {
        todo!()
    }

    fn to_local_operand(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<MirOperand>> {
        todo!()
    }

    fn to_local_call_operand(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<MirOperand>> {
        todo!()
    }

    fn to_call_operand(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        scope: &Scope,
    ) -> MirBuildResult<BlockAnd<MirOperand>> {
        todo!()
    }

    fn to_rvalue(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        scope: &Scope,
    ) -> MirBuildResult<BlockAnd<MirRvalue>> {
        todo!()
    }

    fn build_zero_repeat(
        &mut self,
        block: MirBasicBlockImpl,
        value: &ThirExpr,
        scope: Option<&Scope>,
        outer_source_info: &MirSourceInfo,
    ) -> MirBuildResult<BlockAnd<MirRvalue>> {
        todo!()
    }

    fn statement_expr(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        statement_scope: Option<&Scope>,
    ) -> MirBuildResult<BlockAnd<()>> {
        todo!()
    }

    fn break_scope(
        &mut self,
        block: MirBasicBlockImpl,
        value: Option<&ThirExpr>,
        target: &BreakableTarget,
        source: &MirSourceInfo,
    ) -> MirBuildResult<BlockAnd<()>> {
        todo!()
    }

    fn push_assign_unit(
        &mut self,
        block: &MirBasicBlockImpl,
        place: &MirPlace,
        source: &MirSourceInfo,
    ) {
        todo!()
    }

    fn build_binary_op(
        &mut self,
        block_and: BlockAnd<(MirOperand, MirOperand)>,
        op: &BinaryOperator,
        ty: &Ty,
        span: &MirSpan,
    ) -> MirBuildResult<BlockAnd<MirRvalue>> {
        todo!()
    }

    fn assert_div_overflow(
        &mut self,
        block_and: BlockAnd<(MirOperand, MirOperand)>,
        ty: &Ty,
        assert: MirAssertKind,
        source: &MirSourceInfo,
    ) -> MirBuildResult<BlockAnd<()>> {
        todo!()
    }

    fn assert_no_neg_overflow(
        &mut self,
        block_and: BlockAnd<MirOperand>,
        kind: &ThirExpr,
        type_: &Ty,
        source: &MirSourceInfo,
    ) -> MirBuildResult<BlockAnd<MirOperand>> {
        todo!()
    }

    fn local_scope(&self) -> Scope {
        self.scopes.topmost()
    }

    fn in_scope<T>(
        &mut self,
        scope: Option<&Scope>,
        body: impl FnOnce(&mut Self) -> MirBuildResult<BlockAnd<T>>,
    ) -> MirBuildResult<BlockAnd<T>> {
        todo!()
    }

    fn in_if_then_scope<T>(
        &mut self,
        scope: &Scope,
        source: &MirSpan,
        body: impl FnOnce(&mut Self) -> MirBuildResult<BlockAnd<T>>,
    ) -> MirBuildResult<BlockAnd<MirBasicBlockImpl>> {
        todo!()
    }

    fn in_breakable_scope(
        &mut self,
        loop_block: Option<MirBasicBlockImpl>,
        break_destination: &MirPlace,
        span: &MirSpan,
        action: impl FnOnce(&mut Self) -> MirBuildResult<Option<BlockAnd<()>>>,
    ) -> MirBuildResult<BlockAnd<()>> {
        todo!()
    }

    fn build_exit_tree(
        &mut self,
        drops: &mut DropTree,
        else_scope: &Scope,
        source: &MirSpan,
        continue_block: Option<MirBasicBlockImpl>,
    ) -> Option<BlockAnd<()>> {
        todo!()
    }

    fn push_scope(&mut self, region_scope: &Scope) {
        todo!()
    }

    fn pop_scope<T>(&mut self, block_and: BlockAnd<T>) -> BlockAnd<T> {
        todo!()
    }

    fn build_drops<T>(&mut self, block_and: BlockAnd<T>, scope: &MirScope) -> BlockAnd<T> {
        todo!()
    }

    fn assert(
        &mut self,
        block: &MirBasicBlockImpl,
        cond: MirOperand,
        expected: bool,
        span: &MirSpan,
        msg: MirAssertKind,
    ) -> MirBasicBlockImpl {
        todo!()
    }

    fn diverge_from(&mut self, block: &MirBasicBlockImpl) {
        todo!()
    }

    fn diverge_cleanup(&mut self) -> DropNode {
        todo!()
    }

    fn diverge_cleanup_with_target(&mut self, target: &Scope) -> DropNode {
        todo!()
    }

    fn to_operand(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        scope: Option<&Scope>,
        needs_temporary: NeedsTemporary,
    ) -> MirBuildResult<BlockAnd<MirOperand>> {
        todo!()
    }

    fn to_temp(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        temp_lifetime: Option<&Scope>,
        mutability: Mutability,
    ) -> MirBuildResult<BlockAnd<MirLocal>> {
        todo!()
    }

    fn schedule_drop(
        &mut self,
        region_scope: &Scope,
        local: &MirLocal,
        drop_kind: DropKind,
    ) -> MirBuildResult<()> {
        todo!()
    }

    fn to_constant_thir_expr(&self, expr: &ThirExpr) -> MirBuildResult<MirConstant> {
        todo!()
    }

    fn to_constant_boolean(&self, bool: bool, ty: &Ty, source: &MirSpan) -> MirConstant {
        todo!()
    }

    fn to_constant_long(&self, value: i64, ty: &Ty, source: &MirSpan) -> MirConstant {
        todo!()
    }

    fn outermost_source_info(&self, span: &MirSpan) -> MirSourceInfo {
        MirSourceInfo {
            span: span.clone(),
            scope: self.source_scopes.outermost().clone(),
        }
    }

    pub fn source_info(&self, span: &MirSpan) -> MirSourceInfo {
        MirSourceInfo {
            span: span.clone(),
            scope: self.source_scopes.source_scope.clone(),
        }
    }

    fn is_let(expr: &ThirExpr) -> bool {
        todo!()
    }
}
