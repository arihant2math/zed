//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/MirBuilder.kt

use std::mem;

use rover_base::cancel::check_canceled_current;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsConstant, RsFunction, RsMatchExpr};
use rustc_hash::FxHashMap;
use thiserror::Error;

use crate::mir::building::{
    self, BasicBlocksBuilder, BlockAnd, BlockAndExt, BreakableScope, BreakableTarget, DropKind,
    DropNode, DropTree, ExitScopes, IfThenScope, LocalsBuilder, MirScope, MirTestExt, MirTestKind,
    NeedsTemporary, PlaceBuilder, Scopes, SourceScopesBuilder, Unwind,
};
use crate::mir::schemas::impls::{MirBasicBlockImpl, MirBodyImpl};
use crate::mir::schemas::{
    AggregateKind, Contents, FakeReadCause, MirArm, MirAssertKind, MirBinaryOperator,
    MirBinaryOperatorExt, MirBinding, MirBindingForm, MirBindingMode, MirBorrowKind, MirCandidate,
    MirCastTy, MirCategory, MirClearCrossCrate, MirConstValue, MirConstant, MirLocal,
    MirLocalForNode, MirLocalInfo, MirMatchPair, MirOperand, MirPlace, MirProjectionElem,
    MirRvalue, MirScalar, MirScalarInt, MirSourceInfo, MirSourceScope, MirSpan, MirSpanReference,
    MirVarBindingForm, MirVarDebugInfo,
};
use crate::mir::{
    UtilsArithmeticOpExt, UtilsPsiElementExt, UtilsScopeExt, UtilsScopeTreeExt, UtilsTyExt,
    UtilsTyIntegerExt,
};
use crate::psi::element::{
    AnyRsElement, AnyRsInferenceContextOwner, AnyRsItemElement, PsiElement, PsiNode,
};
use crate::psi::ext::{
    ArithmeticOp, BinaryOperator, ComparisonOp, EqualityOp, LogicOp, RsEnumItemExt,
    RsFieldsOwnerExt, RsFunctionExt, RsLitExprExt, UnaryOperator,
};
use crate::psi::rs_file::RsFile;
use crate::resolve::ImplLookup;
use crate::thir::{
    LocalVar, MirrorRsStructOrEnumItemElementExt, Thir, ThirAssignee, ThirAssigneeProjection,
    ThirBindingMode, ThirBlock, ThirError, ThirExpr, ThirExprKind, ThirFieldPat, ThirParam,
    ThirPat, ThirPatExt, ThirPatKind, ThirStatementKind,
};
use crate::types::ExtensionsRsTypeReferenceExt;
use crate::types::regions::{Scope, ScopeTree, get_region_scope_tree};
use crate::types::ty::{AnyRsStructOrEnumItemElement, Mutability, Ty, TyInteger, TyKind, TyTuple};

mod block;
mod expr;
mod matching;
mod rvalue;
mod scope;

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

fn illegal_state(message: impl Into<String>) -> MirBuildError {
    MirBuildError::IllegalState(message.into())
}

fn thir_error(error: ThirError) -> MirBuildError {
    MirBuildError::IllegalState(error.to_string())
}

/// Collects the leaf candidates of `candidate`, i.e. the candidates without subcandidates.
fn collect_leaves<'a>(candidate: &'a mut MirCandidate, leaves: &mut Vec<&'a mut MirCandidate>) {
    if candidate.subcandidates.is_empty() {
        leaves.push(candidate);
    } else {
        for subcandidate in &mut candidate.subcandidates {
            collect_leaves(subcandidate, leaves);
        }
    }
}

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
        let mut bodies = Vec::new();
        Self::build_to_list(db, &mut bodies, &AnyRsElement::from(file.clone()))?;
        Ok(bodies)
    }

    fn build_to_list(
        db: &'db RoverDb,
        bodies: &mut Vec<MirBodyImpl>,
        element: &AnyRsElement,
    ) -> MirBuildResult<()> {
        for child in element.children_of_type::<AnyRsItemElement>(db) {
            match child {
                AnyRsItemElement::Constant(constant) => {
                    bodies.push(Self::build_rs_constant(db, &constant)?);
                }
                AnyRsItemElement::Function(function) => {
                    bodies.push(Self::build_rs_function(db, &function)?);
                }
                AnyRsItemElement::ImplItem(impl_item) => {
                    if let Some(members) = impl_item.members(db) {
                        Self::build_to_list(db, bodies, &AnyRsElement::from(members))?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub fn build_rs_constant(
        db: &'db RoverDb,
        constant: &PsiNode<RsConstant>,
    ) -> MirBuildResult<MirBodyImpl> {
        let type_reference = constant.type_reference(db);
        let return_ty = type_reference
            .as_ref()
            .map(|it| it.norm_type(db))
            .ok_or_else(|| illegal_state("Could not get return type"))?;
        let return_span = type_reference
            .as_ref()
            .map(|it| it.as_span())
            .ok_or_else(|| illegal_state("Could not find return type source"))?;
        let owner = AnyRsInferenceContextOwner::from(constant.clone());
        let builder = MirBuilder::new(
            db,
            AnyRsElement::from(constant.clone()),
            ImplLookup::relative_to(db, constant),
            get_region_scope_tree(db, &owner),
            true,
            constant.as_span(),
            0,
            return_ty,
            return_span,
        );
        let thir = Thir::from_rs_constant(db, constant).map_err(thir_error)?;
        builder.build_constant(&thir)
    }

    pub fn build_rs_function(
        db: &'db RoverDb,
        function: &PsiNode<RsFunction>,
    ) -> MirBuildResult<MirBodyImpl> {
        let return_span = match function.ret_type(db) {
            Some(ret_type) => ret_type
                .type_reference(db)
                .map(|it| it.as_span())
                .ok_or_else(|| {
                    illegal_state("Could not get type reference from function return type")
                })?,
            None => function
                .block(db)
                .map(|it| it.as_start_span())
                .ok_or_else(|| illegal_state("Could not get block of function"))?,
        };

        let body = function
            .block(db)
            .ok_or_else(|| illegal_state("Could not get block of function"))?;

        let thir = Thir::from_rs_function(db, function).map_err(thir_error)?;

        let owner = AnyRsInferenceContextOwner::from(function.clone());
        let builder = MirBuilder::new(
            db,
            AnyRsElement::from(function.clone()),
            ImplLookup::relative_to(db, function),
            get_region_scope_tree(db, &owner),
            true,
            function.as_span(),
            thir.params.len(),
            function.norm_return_type(db),
            return_span,
        );

        builder.build_function(&thir, &AnyRsElement::from(body))
    }

    fn unit_temp(&mut self) -> MirPlace {
        if let Some(unit_temp) = &self.unit_temp {
            return unit_temp.clone();
        }
        let source = self.outermost_source_info(&self.span);
        let unit_temp = self
            .local_decls
            .new_local(Mutability::Mutable, false, None, None, Ty::unit(), source)
            .into_place();
        self.unit_temp = Some(unit_temp.clone());
        unit_temp
    }

    pub fn build_function(
        mut self,
        thir: &Thir,
        body: &AnyRsElement,
    ) -> MirBuildResult<MirBodyImpl> {
        let call_site = Scope::CallSite(body.clone());
        self.in_scope(Some(&call_site), |this| {
            let fn_end_span = this.span.end();
            let return_place = this.local_decls.return_place();
            let return_block_and =
                this.in_breakable_scope(None, &return_place, &fn_end_span, |this| {
                    let arguments = Scope::Arguments(body.clone());
                    this.in_scope(Some(&arguments), |this| {
                        let start = this.basic_blocks.start_block().block;
                        this.args_and_body(start, &thir.expr, &thir.params, &arguments)
                    })
                    .map(Some)
                })?;
            let source = this.source_info(&fn_end_span);
            return_block_and.block.terminate_with_return(Some(source));
            this.build_drop_trees();
            Ok(return_block_and)
        })?;
        Ok(self.finish())
    }

    pub fn build_constant(mut self, thir: &Thir) -> MirBuildResult<MirBodyImpl> {
        let start = self.basic_blocks.start_block().block;
        let return_place = self.local_decls.return_place();
        let block_and = self.expr_into_place(start, &thir.expr, &return_place)?;
        let source = self.source_info(&self.element.as_span());
        block_and.block.terminate_with_return(Some(source));
        self.build_drop_trees();
        Ok(self.finish())
    }

    fn finish(self) -> MirBodyImpl {
        MirBodyImpl {
            source_element: self.element,
            basic_blocks: self.basic_blocks.build(),
            local_decls: self.local_decls.build(),
            span: self.span,
            source_scopes: self.source_scopes.build(),
            arg_count: self.arg_count,
            var_debug_info: self.var_debug_info,
        }
    }

    fn args_and_body(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        arguments: &[ThirParam],
        argument_scope: &Scope,
    ) -> MirBuildResult<BlockAnd<()>> {
        for (index, param) in arguments.iter().enumerate() {
            let span = param
                .pat
                .as_ref()
                .map_or_else(|| self.span.clone(), |pat| pat.source.clone());
            let source_info = self.outermost_source_info(&span);
            let arg_local = self
                .local_decls
                .new_local(
                    Mutability::Mutable,
                    false,
                    None,
                    None,
                    param.ty.clone(),
                    source_info.clone(),
                )
                .into_place();
            if let Some(name) = param.pat.as_ref().and_then(|pat| pat.simple_ident()) {
                self.var_debug_info.push(MirVarDebugInfo::new(
                    name,
                    source_info,
                    Contents::Place(arg_local),
                    Some(index + 1),
                ));
            }
        }

        for (index, param) in arguments.iter().enumerate() {
            let local = self.local_decls[index + 1].clone();
            self.schedule_drop(argument_scope, &local, DropKind::Value)?;
            let Some(pat) = &param.pat else {
                continue;
            };
            let original_source_scope = self.source_scopes.source_scope.clone();
            match &pat.kind {
                ThirPatKind::Binding {
                    mutability,
                    mode: ThirBindingMode::ByValue,
                    variable,
                    subpattern: None,
                    ..
                } => {
                    let binding_form = match param.self_kind {
                        Some(self_kind) => MirBindingForm::ImplicitSelf(self_kind),
                        None => MirBindingForm::Var(MirVarBindingForm::new(
                            MirBindingMode::BindByValue(*mutability),
                            param.ty_span.clone(),
                            Some((None, pat.source.clone())),
                            pat.source.clone(),
                        )),
                    };
                    let source = MirSourceInfo::new(
                        local.source.span.clone(),
                        self.source_scopes.source_scope.clone(),
                    );
                    self.local_decls.update(
                        index + 1,
                        *mutability,
                        source,
                        MirLocalInfo::User(MirClearCrossCrate::Set(binding_form)),
                    );
                    self.var_indices.insert(
                        variable.clone(),
                        MirLocalForNode::One(self.local_decls[index + 1].clone()),
                    );
                }
                _ => {
                    return Err(MirBuildError::NotImplemented(
                        "non-binding parameter patterns",
                    ));
                }
            }
            self.source_scopes.source_scope = original_source_scope;
        }

        let return_place = self.local_decls.return_place();
        self.expr_into_place(block, expr, &return_place)
    }

    fn build_drop_trees(&mut self) {
        self.build_unwind_tree();
    }

    fn build_unwind_tree(&mut self) {
        let blocks = self
            .scopes
            .unwind_drops
            .build_mir(Unwind::new(&mut self.basic_blocks), None);
        if let Some(block) = blocks.get(&self.scopes.unwind_drops.root) {
            block.terminate_with_resume(Some(self.outermost_source_info(&self.span)));
        }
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
        match &expr.kind {
            ThirExprKind::Let { .. } => true,
            ThirExprKind::Scope { expr, .. } => Self::is_let(expr),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(has_guard: bool) -> MirCandidate {
        let pattern = ThirPat::new(ThirPatKind::Wild, Ty::unknown(), MirSpan::Fake);
        MirCandidate::new(PlaceBuilder::new(MirLocal::fake()), pattern, has_guard)
    }

    #[test]
    fn collect_leaves_visits_leaves_left_to_right() {
        let mut inner = candidate(false);
        inner.subcandidates = vec![candidate(true), candidate(false)];
        let mut root = candidate(false);
        root.subcandidates = vec![inner, candidate(true)];

        let mut leaves = Vec::new();
        collect_leaves(&mut root, &mut leaves);

        let guards = leaves.iter().map(|it| it.has_guard).collect::<Vec<_>>();
        assert_eq!(guards, [true, false, true]);
    }

    #[test]
    fn collect_leaves_of_a_leaf_is_itself() {
        let mut leaf = candidate(true);
        let mut leaves = Vec::new();
        collect_leaves(&mut leaf, &mut leaves);
        assert_eq!(leaves.len(), 1);
    }
}
