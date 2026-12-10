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

#[allow(clippy::wrong_self_convention)]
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

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/into.rs#L18
    fn expr_into_place(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        place: &MirPlace,
    ) -> MirBuildResult<BlockAnd<()>> {
        check_canceled_current();
        let source = self.source_info(&expr.span);
        match &expr.kind {
            ThirExprKind::Unary { .. }
            | ThirExprKind::Binary { .. }
            | ThirExprKind::Box
            | ThirExprKind::Cast { .. }
            | ThirExprKind::Pointer
            | ThirExprKind::Repeat { .. }
            | ThirExprKind::Array { .. }
            | ThirExprKind::Tuple { .. }
            | ThirExprKind::Closure
            | ThirExprKind::ConstBlock { .. }
            | ThirExprKind::Literal { .. }
            | ThirExprKind::NamedConst { .. }
            | ThirExprKind::NonHirLiteral
            | ThirExprKind::ZstLiteral
            | ThirExprKind::ConstParam
            | ThirExprKind::ThreadLocalRef
            | ThirExprKind::StaticRef
            | ThirExprKind::OffsetOf => {
                let BlockAnd {
                    block,
                    elem: rvalue,
                } = self.to_local_rvalue(block, expr)?;
                Ok(block.push_assign(place.clone(), rvalue, source).and_unit())
            }
            ThirExprKind::Scope { region_scope, expr } => self
                .in_scope(Some(region_scope), |this| {
                    this.expr_into_place(block, expr, place)
                }),
            ThirExprKind::Block { block: ast_block } => {
                self.ast_block_into_place(block, ast_block, place, &expr.span)
            }
            ThirExprKind::Logical { op, left, right } => {
                let shortcircuit_block = self.basic_blocks.new(false);
                let else_block = self.basic_blocks.new(false);
                let join_block = self.basic_blocks.new(false);
                let BlockAnd { block, elem } = self.to_local_operand(block, left)?;
                match op {
                    LogicOp::And => block.terminate_with_if(
                        elem,
                        else_block.clone(),
                        shortcircuit_block.clone(),
                        Some(source.clone()),
                    ),
                    LogicOp::Or => block.terminate_with_if(
                        elem,
                        shortcircuit_block.clone(),
                        else_block.clone(),
                        Some(source.clone()),
                    ),
                }
                let shortcircuit_value = match op {
                    LogicOp::And => self.to_constant_boolean(false, &Ty::bool(), &expr.span),
                    LogicOp::Or => self.to_constant_boolean(true, &Ty::bool(), &expr.span),
                };
                shortcircuit_block.push_assign(
                    place.clone(),
                    MirRvalue::Use(MirOperand::Constant(shortcircuit_value)),
                    source.clone(),
                );
                shortcircuit_block.terminate_with_goto(join_block.clone(), Some(source.clone()));
                let right = self.to_local_operand(else_block, right)?;
                right
                    .block
                    .push_assign(place.clone(), MirRvalue::Use(right.elem), source.clone())
                    .terminate_with_goto(join_block.clone(), Some(source));
                Ok(join_block.and_unit())
            }
            ThirExprKind::If {
                if_then_scope,
                cond,
                then,
                else_,
            } => {
                let condition_scope = self.local_scope();

                let BlockAnd {
                    block: then_block,
                    elem: else_block,
                } = self.in_scope(Some(if_then_scope), |this| {
                    let source_info = if Self::is_let(cond) {
                        let variable_scope = this.source_scopes.new_source_scope(then.span.clone());
                        this.source_scopes.source_scope = variable_scope.clone();
                        MirSourceInfo::new(then.span.clone(), variable_scope)
                    } else {
                        this.source_info(&then.span)
                    };

                    this.in_if_then_scope(&condition_scope, &then.span, |this| {
                        let block = this
                            .then_else_break(
                                block,
                                cond,
                                Some(&condition_scope),
                                &condition_scope,
                                &source_info,
                            )?
                            .block;
                        this.expr_into_place(block, then, place)
                    })
                })?;

                let else_block = match else_ {
                    Some(else_) => self.expr_into_place(else_block, else_, place)?.block,
                    None => {
                        let source = self.source_info(&expr.span.end());
                        self.push_assign_unit(&else_block, place, &source);
                        else_block
                    }
                };

                let join_block = self.basic_blocks.new(false);
                then_block.terminate_with_goto(join_block.clone(), Some(source.clone()));
                else_block.terminate_with_goto(join_block.clone(), Some(source));

                Ok(join_block.and_unit())
            }
            ThirExprKind::Loop { body } => {
                let loop_block = self.basic_blocks.new(false);
                block.terminate_with_goto(loop_block.clone(), Some(source.clone()));
                self.in_breakable_scope(Some(loop_block.clone()), place, &expr.span, |this| {
                    let body_block = this.basic_blocks.new(false);
                    loop_block.terminate_with_false_unwind(
                        body_block.clone(),
                        None,
                        Some(source.clone()),
                    );
                    this.diverge_from(&loop_block);
                    let unit_temp = this.unit_temp();
                    let body_block_end = this.expr_into_place(body_block, body, &unit_temp)?;
                    body_block_end
                        .block
                        .terminate_with_goto(loop_block, Some(source));
                    Ok(None)
                })
            }
            ThirExprKind::Call {
                callee,
                args,
                from_call,
                ..
            } => {
                let BlockAnd {
                    mut block,
                    elem: callee,
                } = self.to_local_operand(block, callee)?;
                let mut operands = Vec::with_capacity(args.len());
                for arg in args {
                    let operand = self.to_local_call_operand(block, arg)?;
                    block = operand.block;
                    operands.push(operand.elem);
                }
                let success = self.basic_blocks.new(false);
                let target = (!expr.ty.is_never()).then(|| success.clone());
                block.terminate_with_call(
                    callee,
                    operands,
                    place.clone(),
                    target,
                    None,
                    *from_call,
                    Some(source),
                );
                self.diverge_from(&block);
                Ok(success.and_unit())
            }
            ThirExprKind::NeverToAny { span_expr } => {
                let topmost = self.scopes.topmost();
                let block = self
                    .to_temp(block, span_expr, Some(&topmost), Mutability::Mutable)?
                    .block;
                block.terminate_with_unreachable(Some(source));
                Ok(self.basic_blocks.new(false).and_unit())
            }
            ThirExprKind::Continue { .. }
            | ThirExprKind::Break { .. }
            | ThirExprKind::Return { .. } => self.statement_expr(block, expr, None),
            ThirExprKind::VarRef { .. }
            | ThirExprKind::UpvarRef
            | ThirExprKind::PlaceTypeAscription
            | ThirExprKind::ValueTypeAscription
            | ThirExprKind::Index { .. }
            | ThirExprKind::Deref { .. }
            | ThirExprKind::Field { .. } => {
                let BlockAnd {
                    block,
                    elem: source_place,
                } = self.to_place(block, expr)?;
                let operand = self.consume_by_copy_or_move(source_place);
                block.push_assign(place.clone(), MirRvalue::Use(operand), source);
                Ok(block.and_unit())
            }
            ThirExprKind::Assign { .. } | ThirExprKind::AssignOp { .. } => {
                let block = self.statement_expr(block, expr, None)?.block;
                self.push_assign_unit(&block, place, &source);
                Ok(block.and_unit())
            }
            ThirExprKind::Adt {
                definition,
                variant_index,
                fields,
                base,
            } => {
                // First process the set of fields that were provided, evaluating them in the
                // order given by the user.
                let mut block = block;
                let mut fields_map = FxHashMap::default();
                for field in fields {
                    let topmost = self.scopes.topmost();
                    let operand =
                        self.to_operand(block, &field.expr, Some(&topmost), NeedsTemporary::Maybe)?;
                    block = operand.block;
                    fields_map.insert(field.name, operand.elem);
                }

                if base.is_some() {
                    return Err(MirBuildError::NotImplemented(
                        "functional record update syntax",
                    ));
                }
                let field_count = definition
                    .variant(self.db, *variant_index)
                    .fields(self.db)
                    .len();
                let operands = (0..field_count)
                    .map(|index| {
                        fields_map.remove(&index).ok_or_else(|| {
                            illegal_state("Mismatched fields in struct literal and definition")
                        })
                    })
                    .collect::<MirBuildResult<Vec<_>>>()?;

                let rvalue = MirRvalue::Aggregate {
                    operands,
                    kind: AggregateKind::Adt {
                        definition: definition.clone(),
                        variant_index: *variant_index,
                        ty: expr.ty.clone(),
                    },
                };
                Ok(block.push_assign(place.clone(), rvalue, source).and_unit())
            }
            ThirExprKind::Use { source: inner } => self.expr_into_place(block, inner, place),
            ThirExprKind::Borrow { kind, arg } => {
                let BlockAnd {
                    block,
                    elem: arg_place,
                } = match kind {
                    MirBorrowKind::Shared => self.to_read_only_place(block, arg)?,
                    _ => self.to_place(block, arg)?,
                };
                let borrow = MirRvalue::Ref {
                    borrow_kind: *kind,
                    place: arg_place,
                };
                block.push_assign(place.clone(), borrow, source);
                Ok(block.and_unit())
            }
            ThirExprKind::Match {
                expr: scrutinee,
                arms,
            } => self.match_expr(block, place, &expr.span, scrutinee, arms),
            ThirExprKind::Let {
                pat,
                expr: scrutinee,
            } => {
                let scope = self.local_scope();
                let BlockAnd {
                    block: true_block,
                    elem: false_block,
                } = self.in_if_then_scope(&scope, &expr.span, |this| {
                    this.lower_let_expr(block, scrutinee, pat, &scope, None, &expr.span, true)
                })?;

                let true_constant = MirConstant::value(
                    MirConstValue::Scalar(MirScalar::from_boolean(true)),
                    Ty::bool(),
                    expr.span.clone(),
                );
                true_block.push_assign_constant(place.clone(), true_constant, source.clone());

                let false_constant = MirConstant::value(
                    MirConstValue::Scalar(MirScalar::from_boolean(false)),
                    Ty::bool(),
                    expr.span.clone(),
                );
                false_block.push_assign_constant(place.clone(), false_constant, source.clone());

                let join_block = self.basic_blocks.new(false);
                true_block.terminate_with_goto(join_block.clone(), Some(source.clone()));
                false_block.terminate_with_goto(join_block.clone(), Some(source));
                Ok(join_block.and_unit())
            }
            ThirExprKind::AddressOf => Err(MirBuildError::NotImplemented("raw borrows")),
            ThirExprKind::InlineAsm => Err(MirBuildError::NotImplemented("inline assembly")),
            ThirExprKind::Yield => Err(MirBuildError::NotImplemented("yield expressions")),
        }
    }

    /// Adds a new temporary value of type `ty`.
    ///
    /// No cleanup is scheduled for this temporary: call `schedule_drop` once it is initialized.
    pub fn temp(&mut self, ty: &Ty, span: &MirSpan) -> MirPlace {
        let source = self.outermost_source_info(span);
        let temp =
            self.local_decls
                .new_local(Mutability::Mutable, true, None, None, ty.clone(), source);
        MirPlace::new(temp, Vec::new())
    }

    fn consume_by_copy_or_move(&self, place: MirPlace) -> MirOperand {
        if place.ty(self.db).ty.is_moves_by_default(&self.impl_lookup) {
            MirOperand::Move(place)
        } else {
            MirOperand::Copy(place)
        }
    }

    fn to_read_only_place(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<MirPlace>> {
        Ok(self
            .to_read_only_place_builder(block, expr)?
            .map(|it| it.to_place()))
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/as_place.rs#L357
    fn to_place(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<MirPlace>> {
        Ok(self.to_place_builder(block, expr)?.map(|it| it.to_place()))
    }

    fn to_read_only_place_builder(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<PlaceBuilder>> {
        self.expr_to_place(block, expr, Mutability::Immutable, None)
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/as_place.rs#L368
    fn to_place_builder(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<PlaceBuilder>> {
        self.expr_to_place(block, expr, Mutability::Mutable, None)
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/as_place.rs#L404
    fn expr_to_place(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        mutability: Mutability,
        fake_borrow_temps: Option<&mut Vec<MirLocal>>,
    ) -> MirBuildResult<BlockAnd<PlaceBuilder>> {
        let source_info = self.source_info(&expr.span);
        match &expr.kind {
            ThirExprKind::Scope {
                region_scope,
                expr: inner,
            } => self.in_scope(Some(region_scope), |this| {
                this.expr_to_place(block, inner, mutability, fake_borrow_temps)
            }),
            ThirExprKind::Field {
                expr: inner,
                field_index,
            } => {
                let place_builder =
                    self.expr_to_place(block, inner, mutability, fake_borrow_temps)?;
                if let TyKind::Adt(adt) = inner.ty.kind()
                    && let AnyRsStructOrEnumItemElement::EnumItem(_) = adt.item
                {
                    return Err(MirBuildError::NotImplemented(
                        "field access of an enum variant",
                    ));
                }
                Ok(place_builder.map(|it| it.field(*field_index, expr.ty.clone())))
            }
            ThirExprKind::Deref { arg } => Ok(self
                .expr_to_place(block, arg, mutability, fake_borrow_temps)?
                .map(PlaceBuilder::deref)),
            ThirExprKind::Index { lhs, index } => self.lower_index_expression(
                block,
                lhs,
                index,
                mutability,
                fake_borrow_temps,
                expr.temp_lifetime.as_ref(),
                &expr.span,
                &source_info,
            ),
            ThirExprKind::UpvarRef => Err(MirBuildError::NotImplemented("upvar references")),
            ThirExprKind::VarRef { local } => {
                let local = self.var_local(local)?;
                Ok(block.and(PlaceBuilder::new(local)))
            }
            ThirExprKind::PlaceTypeAscription => {
                Err(MirBuildError::NotImplemented("place type ascriptions"))
            }
            ThirExprKind::ValueTypeAscription => {
                Err(MirBuildError::NotImplemented("value type ascriptions"))
            }
            ThirExprKind::Array { .. }
            | ThirExprKind::Tuple { .. }
            | ThirExprKind::Cast { .. }
            | ThirExprKind::Adt { .. }
            | ThirExprKind::Closure
            | ThirExprKind::Unary { .. }
            | ThirExprKind::Binary { .. }
            | ThirExprKind::Logical { .. }
            | ThirExprKind::Box
            | ThirExprKind::Use { .. }
            | ThirExprKind::NeverToAny { .. }
            | ThirExprKind::Pointer
            | ThirExprKind::Repeat { .. }
            | ThirExprKind::Borrow { .. }
            | ThirExprKind::AddressOf
            | ThirExprKind::Match { .. }
            | ThirExprKind::If { .. }
            | ThirExprKind::Loop { .. }
            | ThirExprKind::Block { .. }
            | ThirExprKind::Let { .. }
            | ThirExprKind::Assign { .. }
            | ThirExprKind::AssignOp { .. }
            | ThirExprKind::Break { .. }
            | ThirExprKind::Continue { .. }
            | ThirExprKind::Return { .. }
            | ThirExprKind::Literal { .. }
            | ThirExprKind::NamedConst { .. }
            | ThirExprKind::NonHirLiteral
            | ThirExprKind::ZstLiteral
            | ThirExprKind::ConstParam
            | ThirExprKind::ConstBlock { .. }
            | ThirExprKind::StaticRef
            | ThirExprKind::InlineAsm
            | ThirExprKind::OffsetOf
            | ThirExprKind::Yield
            | ThirExprKind::ThreadLocalRef
            | ThirExprKind::Call { .. } => Ok(self
                .to_temp(block, expr, expr.temp_lifetime.as_ref(), mutability)?
                .map(PlaceBuilder::new)),
        }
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
        let is_outermost_index = fake_borrow_temps.is_none();
        let mut outermost_fake_borrow_temps = Vec::new();
        let fake_borrow_temps = match fake_borrow_temps {
            Some(temps) => temps,
            None => &mut outermost_fake_borrow_temps,
        };

        let BlockAnd {
            block,
            elem: base_place,
        } = self.expr_to_place(block, base, mutability, Some(&mut *fake_borrow_temps))?;

        // Making this a *fresh* temporary means we do not have to worry about the index changing
        // later: nothing will ever change this temporary. The "retagging" transformation (for
        // Stacked Borrows) relies on this.
        let BlockAnd { block, elem: idx } =
            self.to_temp(block, index, temp_lifetime, Mutability::Immutable)?;

        let mut block = self.bounds_check(block, &base_place, &idx, span, source_info);

        if is_outermost_index {
            block = self.read_fake_borrows(block, fake_borrow_temps, source_info);
        } else {
            self.add_fake_borrows_of_base(&base_place.to_place())?;
        }

        Ok(block.and(base_place.index(idx)))
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_let_expr(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        pat: &ThirPat,
        else_target: &Scope,
        source_scope: Option<&MirSourceScope>,
        _span: &MirSpan,
        declare_bindings: bool,
    ) -> MirBuildResult<BlockAnd<()>> {
        let BlockAnd {
            block,
            elem: expr_place_builder,
        } = self.lower_scrutinee(block, expr)?;
        let wildcard = ThirPat::new(ThirPatKind::Wild, pat.ty.clone(), MirSpan::Fake);
        let mut candidates = [
            MirCandidate::new(expr_place_builder.clone(), pat.clone(), false),
            MirCandidate::new(expr_place_builder.clone(), wildcard, false),
        ];
        self.lower_match_tree(block, &pat.source, &pat.source, false, &mut candidates)?;
        let [guard_candidate, otherwise_candidate] = &candidates;
        let expr_place = expr_place_builder.try_to_place();
        let otherwise_post_guard_block = otherwise_candidate
            .pre_binding_block
            .clone()
            .ok_or_else(|| illegal_state("The otherwise candidate of a let has no block"))?;
        let else_source = self.source_info(&expr.span);
        self.break_for_else(&otherwise_post_guard_block, else_target, &else_source)?;

        if declare_bindings {
            self.declare_bindings(
                source_scope.cloned(),
                &pat.source,
                pat,
                None,
                Some((expr_place, expr.span.clone())),
            )?;
        }

        let outer_source_info = self.source_info(&pat.source);
        let post_guard_block =
            self.bind_pattern(&outer_source_info, guard_candidate, &expr.span, None, false)?;
        Ok(post_guard_block.and_unit())
    }

    fn bounds_check(
        &mut self,
        block: MirBasicBlockImpl,
        slice: &PlaceBuilder,
        index: &MirLocal,
        span: &MirSpan,
        source_info: &MirSourceInfo,
    ) -> MirBasicBlockImpl {
        let len = self
            .local_decls
            .new_local(
                Mutability::Mutable,
                false,
                None,
                None,
                Ty::integer(TyInteger::USize),
                self.outermost_source_info(span),
            )
            .into_place();
        let lt = self
            .local_decls
            .new_local(
                Mutability::Mutable,
                false,
                None,
                None,
                Ty::bool(),
                self.outermost_source_info(span),
            )
            .into_place();
        let index_place = MirPlace::new(index.clone(), Vec::new());

        // len = len(slice)
        let block = block.push_assign(
            len.clone(),
            MirRvalue::Len(slice.to_place()),
            source_info.clone(),
        );
        // lt = idx < len
        let block = block.push_assign(
            lt.clone(),
            MirRvalue::BinaryOpUse {
                op: MirBinaryOperator::Comparison(ComparisonOp::Lt),
                left: MirOperand::Copy(index_place.clone()),
                right: MirOperand::Copy(len.clone()),
            },
            source_info.clone(),
        );

        let msg = MirAssertKind::BoundsCheck {
            len: MirOperand::Move(len),
            index: MirOperand::Copy(index_place),
        };
        self.assert(&block, MirOperand::Move(lt), true, span, msg)
    }

    fn add_fake_borrows_of_base(&self, base_place: &MirPlace) -> MirBuildResult<()> {
        let place_ty = base_place.ty(self.db);
        if let TyKind::Slice(_) = place_ty.ty.kind() {
            // We need to create fake borrows to ensure that the bounds check that we just did
            // stays valid. Since we can't assign to unsized values, we only need to ensure that
            // none of the pointers in the base place are modified.
            for (idx, elem) in base_place.projections.iter().enumerate().rev() {
                match elem {
                    MirProjectionElem::Deref => {}
                    MirProjectionElem::Index(_) => {
                        let index_ty = MirPlace::ty_from(
                            self.db,
                            &base_place.local,
                            &base_place.projections[..idx],
                        );
                        match index_ty.ty.kind() {
                            // The previous index expression has already done any index
                            // expressions needed here.
                            TyKind::Slice(_) => break,
                            TyKind::Array(_) => {}
                            _ => return Err(illegal_state("unexpected index base")),
                        }
                    }
                    MirProjectionElem::Field { .. }
                    | MirProjectionElem::Downcast { .. }
                    | MirProjectionElem::ConstantIndex { .. } => {}
                }
            }
        }
        Ok(())
    }

    fn read_fake_borrows(
        &mut self,
        block: MirBasicBlockImpl,
        fake_borrow_temps: &[MirLocal],
        source_info: &MirSourceInfo,
    ) -> MirBasicBlockImpl {
        // All indexes have been evaluated now, read all of the fake borrows so that they are
        // live across those index expressions.
        fake_borrow_temps.iter().fold(block, |block, temp| {
            block.push_fake_read(
                FakeReadCause::ForIndex,
                MirPlace::new(temp.clone(), Vec::new()),
                source_info.clone(),
            )
        })
    }

    fn then_else_break(
        &mut self,
        block: MirBasicBlockImpl,
        cond: &ThirExpr,
        temp_scope_override: Option<&Scope>,
        break_scope: &Scope,
        variable_source: &MirSourceInfo,
    ) -> MirBuildResult<BlockAnd<()>> {
        match &cond.kind {
            ThirExprKind::Scope { region_scope, expr } => {
                self.in_scope(Some(region_scope), |this| {
                    this.then_else_break(
                        block,
                        expr,
                        temp_scope_override,
                        break_scope,
                        variable_source,
                    )
                })
            }
            ThirExprKind::Logical {
                op: LogicOp::And,
                left,
                right,
            } => {
                let left_then_block = self
                    .then_else_break(
                        block,
                        left,
                        temp_scope_override,
                        break_scope,
                        variable_source,
                    )?
                    .block;
                self.then_else_break(
                    left_then_block,
                    right,
                    temp_scope_override,
                    break_scope,
                    variable_source,
                )
            }
            ThirExprKind::Let { pat, expr } => self.lower_let_expr(
                block,
                expr,
                pat,
                break_scope,
                Some(&variable_source.scope),
                &variable_source.span,
                true,
            ),
            _ => {
                let temp_scope = match temp_scope_override {
                    Some(scope) => scope.clone(),
                    None => self.scopes.topmost(),
                };
                let BlockAnd { block, elem: temp } =
                    self.to_temp(block, cond, Some(&temp_scope), Mutability::Mutable)?;
                let operand = MirOperand::Move(MirPlace::new(temp, Vec::new()));
                let then_block = self.basic_blocks.new(false);
                let else_block = self.basic_blocks.new(false);
                let source = self.source_info(&cond.span);
                block.terminate_with_if(
                    operand,
                    then_block.clone(),
                    else_block.clone(),
                    Some(source.clone()),
                );
                self.break_for_else(&else_block, break_scope, &source)?;
                Ok(then_block.and_unit())
            }
        }
    }

    fn break_for_else(
        &mut self,
        block: &MirBasicBlockImpl,
        break_scope: &Scope,
        source: &MirSourceInfo,
    ) -> MirBuildResult<()> {
        let drops = self.drops_after(break_scope);
        let if_then_scope = self
            .scopes
            .if_then_scope
            .as_mut()
            .ok_or_else(|| illegal_state("No enclosing if-then scope found"))?;
        let mut drop_node = if_then_scope.else_drops.root;
        for drop in drops {
            drop_node = if_then_scope.else_drops.add_drop(drop, drop_node);
        }
        if_then_scope.else_drops.add_entry(block.clone(), drop_node);
        block.set_terminator_source(source.clone());
        Ok(())
    }

    /// The drops of all the scopes nested in the innermost scope `scope`, outermost first.
    fn drops_after(&self, scope: &Scope) -> Vec<building::Drop> {
        let skip = self.scopes.scope_index(scope).map_or(0, |index| index + 1);
        self.scopes
            .scopes(false)
            .skip(skip)
            .flat_map(|scope| scope.drops().cloned())
            .collect()
    }

    fn match_expr(
        &mut self,
        block: MirBasicBlockImpl,
        destination: &MirPlace,
        span: &MirSpan,
        scrutinee: &ThirExpr,
        arms: &[MirArm],
    ) -> MirBuildResult<BlockAnd<()>> {
        let BlockAnd {
            block,
            elem: scrutinee_place,
        } = self.lower_scrutinee(block, scrutinee)?;

        let mut candidates = arms
            .iter()
            .map(|arm| {
                MirCandidate::new(
                    scrutinee_place.clone(),
                    arm.pattern.clone(),
                    arm.guard.is_some(),
                )
            })
            .collect::<Vec<_>>();
        let match_has_guard = candidates.iter().any(|it| it.has_guard);

        let match_keyword = span
            .reference()
            .and_then(|it| it.node()?.cast::<RsMatchExpr>())
            .and_then(|it| it.syntax_node(self.db).match_())
            .ok_or_else(|| {
                illegal_state("The span of a match does not refer to a match expression")
            })?;
        let match_start_span = MirSpan::Full(MirSpanReference::token(&match_keyword));
        self.lower_match_tree(
            block,
            &scrutinee.span,
            &match_start_span,
            match_has_guard,
            &mut candidates,
        )?;

        let arm_candidates = arms.iter().zip(candidates.iter()).collect::<Vec<_>>();
        let outer_source_info = self.source_info(span);
        self.lower_match_arms(
            destination,
            &scrutinee_place,
            &scrutinee.span,
            &arm_candidates,
            &outer_source_info,
        )
    }

    fn lower_scrutinee(
        &mut self,
        block: MirBasicBlockImpl,
        scrutinee: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<PlaceBuilder>> {
        let result = self.to_place_builder(block, scrutinee)?;
        if let Some(scrutinee_place) = result.elem.try_to_place() {
            let cause = FakeReadCause::ForMatchedPlace(None);
            let source_info = self.source_info(&scrutinee.span);
            result
                .block
                .push_fake_read(cause, scrutinee_place, source_info);
        }
        Ok(result)
    }

    fn lower_match_tree(
        &mut self,
        block: MirBasicBlockImpl,
        scrutinee_span: &MirSpan,
        match_start_span: &MirSpan,
        _match_has_guard: bool,
        candidates: &mut [MirCandidate],
    ) -> MirBuildResult<()> {
        let mut otherwise = None;
        let mut candidate_refs = candidates.iter_mut().collect::<Vec<_>>();
        self.match_candidates(
            match_start_span,
            scrutinee_span,
            block,
            &mut otherwise,
            &mut candidate_refs,
        )?;

        if let Some(otherwise) = otherwise {
            let source_info = self.source_info(scrutinee_span);
            otherwise.terminate_with_unreachable(Some(source_info));
        }

        // Link each leaf candidate to the `pre_binding_block` of the next one.
        let mut leaves = Vec::new();
        for candidate in candidates.iter_mut() {
            collect_leaves(candidate, &mut leaves);
        }
        for index in 1..leaves.len() {
            let next_pre_binding_block = leaves[index].pre_binding_block.clone();
            leaves[index - 1].next_candidate_pre_binding_block = next_pre_binding_block;
        }

        Ok(())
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
        let mut arm_end_blocks = Vec::with_capacity(arm_candidates.len());
        for &(arm, candidate) in arm_candidates {
            let match_scope = self.local_scope();
            let arm_end_block = self.in_scope(Some(&arm.scope), |this| {
                let match_place = scrutinee_place_builder
                    .try_to_place()
                    .map(|place| (Some(place), scrutinee_span.clone()));
                let scope = this.declare_bindings(
                    None,
                    &arm.span,
                    &arm.pattern,
                    arm.guard.as_ref(),
                    match_place,
                )?;

                let arm_block = this.bind_pattern(
                    outer_source_info,
                    candidate,
                    scrutinee_span,
                    Some((arm, &match_scope)),
                    false,
                )?;

                if let Some(scope) = scope {
                    this.source_scopes.source_scope = scope;
                }

                this.expr_into_place(arm_block, &arm.body, destination)
            })?;
            arm_end_blocks.push(arm_end_block);
        }

        // All the arm blocks will rejoin here.
        let end_block = self.basic_blocks.new(false);
        let end_brace = self.source_info(&outer_source_info.span.end_point());
        for arm_block in arm_end_blocks {
            let block = arm_block.block;
            let last_location = block.statements().last().map(|it| it.source.clone());
            block.terminate_with_goto(
                end_block.clone(),
                Some(last_location.unwrap_or_else(|| end_brace.clone())),
            );
        }

        self.source_scopes.source_scope = outer_source_info.scope.clone();
        Ok(end_block.and_unit())
    }

    /// Binds the variables and ascribes types for a given `match` arm or `let` binding, checking
    /// the guard if there is one. `arm_match_scope` is `Some` if and only if this is called for
    /// a `match` arm.
    fn bind_pattern(
        &mut self,
        _outer_source_info: &MirSourceInfo,
        candidate: &MirCandidate,
        scrutinee_span: &MirSpan,
        arm_match_scope: Option<(&MirArm, &Scope)>,
        storages_alive: bool,
    ) -> MirBuildResult<MirBasicBlockImpl> {
        if candidate.subcandidates.is_empty() {
            // Avoid generating another `BasicBlock` when we only have one candidate.
            self.bind_and_guard_matched_candidate(
                candidate,
                &[],
                scrutinee_span,
                arm_match_scope,
                true,
                storages_alive,
            )
        } else {
            Err(MirBuildError::NotImplemented("binding of or-patterns"))
        }
    }

    fn bind_and_guard_matched_candidate(
        &mut self,
        candidate: &MirCandidate,
        parent_bindings: &[MirBinding],
        _scrutinee_span: &MirSpan,
        arm_match_scope: Option<(&MirArm, &Scope)>,
        schedule_drops: bool,
        storages_alive: bool,
    ) -> MirBuildResult<MirBasicBlockImpl> {
        debug_assert!(candidate.match_pairs.is_empty());
        let candidate_source_info = self.source_info(&candidate.span);
        let mut block = candidate
            .pre_binding_block
            .clone()
            .ok_or_else(|| illegal_state("A matched candidate has no pre-binding block"))?;
        if let Some(next_candidate_pre_binding_block) = &candidate.next_candidate_pre_binding_block
        {
            let fresh_block = self.basic_blocks.new(false);
            block.terminate_with_false_edges(
                fresh_block.clone(),
                Some(next_candidate_pre_binding_block.clone()),
                Some(candidate_source_info),
            );
            block = fresh_block;
        }

        if arm_match_scope.is_some_and(|(arm, _)| arm.guard.is_some()) {
            return Err(MirBuildError::NotImplemented("match guards"));
        }
        let bindings = parent_bindings
            .iter()
            .chain(&candidate.bindings)
            .cloned()
            .collect::<Vec<_>>();
        self.bind_matched_candidate_for_arm_body(
            &block,
            schedule_drops,
            &bindings,
            storages_alive,
        )?;
        Ok(block)
    }

    fn bind_matched_candidate_for_arm_body(
        &mut self,
        block: &MirBasicBlockImpl,
        schedule_drops: bool,
        bindings: &[MirBinding],
        storages_alive: bool,
    ) -> MirBuildResult<()> {
        for binding in bindings {
            let source_info = self.source_info(&binding.span);
            let local = if storages_alive {
                // Here storages are already alive, probably because this is a binding from
                // let-else. We just need to schedule drop for the value.
                self.var_local(&binding.variable)?.into_place()
            } else {
                self.storage_live_binding(block, &binding.variable, &binding.span, schedule_drops)?
            };
            if schedule_drops {
                self.schedule_drop_for_binding(&binding.variable, &binding.span)?;
            }
            let rvalue = match &binding.binding_mode {
                ThirBindingMode::ByValue => {
                    MirRvalue::Use(self.consume_by_copy_or_move(binding.source.clone()))
                }
                ThirBindingMode::ByRef { kind } => MirRvalue::Ref {
                    borrow_kind: *kind,
                    place: binding.source.clone(),
                },
            };
            block.push_assign(local, rvalue, source_info);
        }
        Ok(())
    }

    fn match_candidates(
        &mut self,
        span: &MirSpan,
        scrutinee_span: &MirSpan,
        start_block: MirBasicBlockImpl,
        otherwise_block: &mut Option<MirBasicBlockImpl>,
        candidates: &mut [&mut MirCandidate],
    ) -> MirBuildResult<()> {
        let mut split_or_candidate = false;
        for candidate in candidates.iter_mut() {
            if self.simplify_candidate(candidate)? {
                split_or_candidate = true;
            }
        }

        if split_or_candidate {
            let mut new_candidates = Vec::new();
            for candidate in candidates.iter_mut() {
                collect_leaves(candidate, &mut new_candidates);
            }
            self.match_simplified_candidates(
                span,
                scrutinee_span,
                start_block,
                otherwise_block,
                &mut new_candidates,
            )
        } else {
            self.match_simplified_candidates(
                span,
                scrutinee_span,
                start_block,
                otherwise_block,
                candidates,
            )
        }
    }

    fn simplify_candidate(&mut self, candidate: &mut MirCandidate) -> MirBuildResult<bool> {
        let mut existing_bindings = mem::take(&mut candidate.bindings);
        let mut new_bindings = Vec::new();
        loop {
            let match_pairs = mem::take(&mut candidate.match_pairs);

            if let [match_pair] = match_pairs.as_slice()
                && let ThirPatKind::Or = match_pair.pattern.kind
            {
                return Err(MirBuildError::NotImplemented("or-patterns"));
            }

            let mut changed = false;
            for match_pair in match_pairs {
                if self.simplify_match_pair(&match_pair, candidate)? {
                    changed = true;
                } else {
                    candidate.match_pairs.push(match_pair);
                }
            }

            // Order is important: https://github.com/rust-lang/rust/issues/69971
            let mut bindings = mem::take(&mut candidate.bindings);
            bindings.append(&mut new_bindings);
            new_bindings = bindings;

            if !changed {
                existing_bindings.append(&mut new_bindings);
                candidate.bindings = existing_bindings;
                // Move or-patterns to the end, because they can result in us creating additional
                // candidates, so we want to test them as late as possible.
                candidate
                    .match_pairs
                    .sort_by_key(|it| matches!(it.pattern.kind, ThirPatKind::Or));
                // If we were not able to simplify any, we are done.
                return Ok(false);
            }
        }
    }

    fn simplify_match_pair(
        &mut self,
        match_pair: &MirMatchPair,
        candidate: &mut MirCandidate,
    ) -> MirBuildResult<bool> {
        match &match_pair.pattern.kind {
            ThirPatKind::AscribeUserType | ThirPatKind::Wild => Ok(true),
            ThirPatKind::Binding {
                mode,
                variable,
                subpattern,
                ..
            } => {
                if let Some(source) = match_pair.place.try_to_place() {
                    candidate.bindings.push(MirBinding::new(
                        match_pair.pattern.source.clone(),
                        source,
                        variable.clone(),
                        mode.clone(),
                    ));
                }
                if subpattern.is_some() {
                    return Err(MirBuildError::NotImplemented("bindings with subpatterns"));
                }
                Ok(true)
            }
            ThirPatKind::Const => Err(MirBuildError::NotImplemented("constant patterns")),
            ThirPatKind::Range => Err(MirBuildError::NotImplemented("range patterns")),
            ThirPatKind::Slice => Err(MirBuildError::NotImplemented("slice patterns")),
            ThirPatKind::Variant {
                item,
                variant_index,
                subpatterns,
            } => {
                let irrefutable = item.variants(self.db).len() == 1;
                if irrefutable {
                    let place_builder =
                        match_pair
                            .place
                            .clone()
                            .downcast(self.db, item, *variant_index);
                    candidate
                        .match_pairs
                        .extend(self.field_match_pairs(&place_builder, subpatterns));
                    Ok(true)
                } else {
                    Ok(false)
                }
            }
            ThirPatKind::Array => Err(MirBuildError::NotImplemented("array patterns")),
            ThirPatKind::Leaf { subpatterns } => {
                candidate
                    .match_pairs
                    .extend(self.field_match_pairs(&match_pair.place, subpatterns));
                Ok(true)
            }
            ThirPatKind::Deref { subpattern } => {
                let place_builder = match_pair.place.clone().deref();
                candidate
                    .match_pairs
                    .push(MirMatchPair::new(place_builder, (**subpattern).clone()));
                Ok(true)
            }
            ThirPatKind::Or => Err(MirBuildError::NotImplemented("or-patterns")),
        }
    }

    fn field_match_pairs(
        &self,
        place: &PlaceBuilder,
        subpatterns: &[ThirFieldPat],
    ) -> Vec<MirMatchPair> {
        subpatterns
            .iter()
            .map(|it| {
                let place = place.clone_project(MirProjectionElem::Field {
                    field_index: it.field,
                    elem: it.pattern.ty.clone(),
                });
                MirMatchPair::new(place, it.pattern.clone())
            })
            .collect()
    }

    fn match_simplified_candidates(
        &mut self,
        span: &MirSpan,
        scrutinee_span: &MirSpan,
        start_block: MirBasicBlockImpl,
        otherwise_block: &mut Option<MirBasicBlockImpl>,
        candidates: &mut [&mut MirCandidate],
    ) -> MirBuildResult<()> {
        let matched_count = candidates
            .iter()
            .take_while(|it| it.match_pairs.is_empty())
            .count();
        let (matched_candidates, unmatched_candidates) = candidates.split_at_mut(matched_count);

        let block = if matched_candidates.is_empty() {
            start_block
        } else {
            match self.select_matched_candidates(matched_candidates, start_block) {
                Some(block) => block,
                None => {
                    if unmatched_candidates.is_empty() {
                        // Any remaining candidates are unreachable.
                        return Ok(());
                    }
                    self.basic_blocks.new(false)
                }
            }
        };

        if unmatched_candidates.is_empty() {
            match otherwise_block {
                Some(otherwise_block) => {
                    let source_info = self.source_info(span);
                    block.terminate_with_goto(otherwise_block.clone(), Some(source_info));
                }
                None => *otherwise_block = Some(block),
            }
            return Ok(());
        }

        self.test_candidates_with_or(
            span,
            scrutinee_span,
            unmatched_candidates,
            block,
            otherwise_block,
        )
    }

    fn select_matched_candidates(
        &mut self,
        matched_candidates: &mut [&mut MirCandidate],
        start_block: MirBasicBlockImpl,
    ) -> Option<MirBasicBlockImpl> {
        debug_assert!(!matched_candidates.is_empty());
        debug_assert!(
            matched_candidates
                .iter()
                .all(|it| it.subcandidates.is_empty())
        );

        let fully_matched_with_guard = matched_candidates
            .iter()
            .position(|it| !it.has_guard)
            .unwrap_or(matched_candidates.len().saturating_sub(1));
        let reachable_count = (fully_matched_with_guard + 1).min(matched_candidates.len());
        let (reachable_candidates, unreachable_candidates) =
            matched_candidates.split_at_mut(reachable_count);

        let mut next_prebinding = start_block;
        for candidate in reachable_candidates.iter_mut() {
            debug_assert!(candidate.otherwise_block.is_none());
            debug_assert!(candidate.pre_binding_block.is_none());
            candidate.pre_binding_block = Some(next_prebinding.clone());
            if candidate.has_guard {
                // Create the otherwise block for this candidate, which is the pre-binding block
                // for the next candidate.
                next_prebinding = self.basic_blocks.new(false);
                candidate.otherwise_block = Some(next_prebinding.clone());
            }
        }

        for candidate in unreachable_candidates.iter_mut() {
            debug_assert!(candidate.pre_binding_block.is_none());
            candidate.pre_binding_block = Some(self.basic_blocks.new(false));
        }

        reachable_candidates
            .last()
            .and_then(|it| it.otherwise_block.clone())
    }

    fn test_candidates_with_or(
        &mut self,
        span: &MirSpan,
        scrutinee_span: &MirSpan,
        candidates: &mut [&mut MirCandidate],
        block: MirBasicBlockImpl,
        otherwise_block: &mut Option<MirBasicBlockImpl>,
    ) -> MirBuildResult<()> {
        let first_is_or = candidates
            .first()
            .and_then(|it| it.match_pairs.first())
            .is_some_and(|it| matches!(it.pattern.kind, ThirPatKind::Or));
        if !first_is_or {
            return self.test_candidates(span, scrutinee_span, candidates, block, otherwise_block);
        }

        Err(MirBuildError::NotImplemented("or-patterns"))
    }

    fn test_candidates(
        &mut self,
        span: &MirSpan,
        scrutinee_span: &MirSpan,
        candidates: &mut [&mut MirCandidate],
        block: MirBasicBlockImpl,
        otherwise_block: &mut Option<MirBasicBlockImpl>,
    ) -> MirBuildResult<()> {
        // Extract the match-pair from the highest priority candidate.
        let match_pair = candidates
            .first()
            .and_then(|it| it.match_pairs.first())
            .ok_or_else(|| illegal_state("Tested candidate has no match pairs"))?;
        let mut test = building::MirTest::test(self.db, match_pair);
        let match_place = match_pair.place.clone();

        // Most of the time, the test to perform is simply a function of the main candidate; but
        // for a test like `SwitchInt`, we may want to add cases based on the candidates that are
        // available.
        match &mut test.kind {
            MirTestKind::Switch { variants, .. } => {
                for candidate in candidates.iter() {
                    if !building::add_variants_to_switch(&match_place, candidate, variants) {
                        break;
                    }
                }
            }
            MirTestKind::SwitchInt => {
                return Err(MirBuildError::NotImplemented("switch on integers"));
            }
            MirTestKind::Eq => return Err(MirBuildError::NotImplemented("equality tests")),
            MirTestKind::Range => return Err(MirBuildError::NotImplemented("range tests")),
            MirTestKind::Len => return Err(MirBuildError::NotImplemented("length tests")),
        }

        // Perform the test, branching to one of N blocks. For each of those N possible outcomes,
        // create an (initially empty) vector of candidates. Those are the candidates that still
        // apply if the test has that particular outcome.
        //
        // Sort the candidates into the appropriate vector of `target_candidates`. Note that at
        // some point we may encounter a candidate where the test is not relevant; at that point,
        // we stop sorting.
        let mut target_indices = Vec::new();
        for candidate in candidates.iter_mut() {
            match building::sort_candidate(self.db, &match_place, &test, candidate) {
                Some(index) => target_indices.push(index),
                None => break,
            }
        }
        // At least the first candidate ought to be tested.
        debug_assert!(!target_indices.is_empty());

        let (sorted_candidates, remaining_candidates) =
            candidates.split_at_mut(target_indices.len());
        let mut target_candidates = (0..test.targets(self.db))
            .map(|_| Vec::new())
            .collect::<Vec<Vec<&mut MirCandidate>>>();
        for (candidate, index) in sorted_candidates.iter_mut().zip(target_indices) {
            let target = target_candidates
                .get_mut(index)
                .ok_or_else(|| illegal_state("Candidate sorted into a nonexistent target"))?;
            target.push(&mut **candidate);
        }

        // The `Switch` test builds its target blocks before emitting any statement, so they can
        // be built up front, which lets errors propagate.
        let mut own_remainder_start = None;
        let remainder_start = if remaining_candidates.is_empty() {
            &mut *otherwise_block
        } else {
            &mut own_remainder_start
        };
        let mut target_blocks = Vec::with_capacity(target_candidates.len());
        for mut candidates in target_candidates {
            if candidates.is_empty() {
                let block = match remainder_start {
                    Some(block) => block.clone(),
                    None => {
                        let block = self.basic_blocks.new(false);
                        *remainder_start = Some(block.clone());
                        block
                    }
                };
                target_blocks.push(block);
            } else {
                let candidate_start = self.basic_blocks.new(false);
                self.match_candidates(
                    span,
                    scrutinee_span,
                    candidate_start.clone(),
                    remainder_start,
                    &mut candidates,
                )?;
                target_blocks.push(candidate_start);
            }
        }

        if !remaining_candidates.is_empty() {
            let remainder_block = match own_remainder_start {
                Some(block) => block,
                None => self.basic_blocks.new(false),
            };
            self.match_candidates(
                span,
                scrutinee_span,
                remainder_block,
                otherwise_block,
                remaining_candidates,
            )?;
        }

        self.perform_test(
            span.clone(),
            scrutinee_span.clone(),
            &block,
            &match_place,
            &test,
            move |_| target_blocks,
        );
        Ok(())
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/block.rs#L9
    fn ast_block_into_place(
        &mut self,
        block: MirBasicBlockImpl,
        ast_block: &ThirBlock,
        place: &MirPlace,
        span: &MirSpan,
    ) -> MirBuildResult<BlockAnd<()>> {
        self.in_scope(ast_block.destruction_scope.as_ref(), |this| {
            this.in_scope(Some(&ast_block.region_scope), |this| {
                this.ast_block_stmts_into_place(block, ast_block, place, span)
            })
        })
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/block.rs#L55
    fn ast_block_stmts_into_place(
        &mut self,
        block: MirBasicBlockImpl,
        ast_block: &ThirBlock,
        place: &MirPlace,
        span: &MirSpan,
    ) -> MirBuildResult<BlockAnd<()>> {
        let mut block = block;
        let outer_source_scope = self.source_scopes.source_scope.clone();
        let mut let_scope_count = 0;
        let source = self.source_info(span);
        for statement in &ast_block.statements {
            match &statement.kind {
                ThirStatementKind::Let {
                    remainder_scope,
                    init_scope,
                    pattern,
                    initializer,
                    else_block: None,
                } => {
                    self.push_scope(remainder_scope);
                    let_scope_count += 1;
                    let remainder_span = UtilsScopeExt::span(remainder_scope);
                    let visibility_scope =
                        self.source_scopes.new_source_scope(remainder_span.clone());
                    match initializer {
                        Some(initializer) => {
                            block = self
                                .in_scope(statement.destruction_scope.as_ref(), |this| {
                                    this.in_scope(Some(init_scope), |this| {
                                        this.declare_bindings(
                                            Some(visibility_scope.clone()),
                                            &remainder_span,
                                            pattern,
                                            None,
                                            Some((None, initializer.span.clone())),
                                        )?;
                                        this.expr_into_pattern(block, pattern, initializer)
                                    })
                                })?
                                .block;
                        }
                        None => {
                            block = self
                                .in_scope(statement.destruction_scope.as_ref(), |this| {
                                    this.in_scope(Some(init_scope), |this| {
                                        this.declare_bindings(
                                            Some(visibility_scope.clone()),
                                            &remainder_span,
                                            pattern,
                                            None,
                                            None,
                                        )?;
                                        Ok(block.and_unit())
                                    })
                                })?
                                .block;
                            Self::visit_primary_bindings(
                                pattern,
                                &mut |_, _, _, variable, span, _| {
                                    self.storage_live_binding(&block, variable, span, true)?;
                                    self.schedule_drop_for_binding(variable, span)
                                },
                            )?;
                        }
                    }
                    self.source_scopes.source_scope = visibility_scope;
                }
                ThirStatementKind::Expr { scope, expr } => {
                    block = self
                        .in_scope(statement.destruction_scope.as_ref(), |this| {
                            this.in_scope(Some(scope), |this| {
                                this.statement_expr(block, expr, Some(scope))
                            })
                        })?
                        .block;
                }
                ThirStatementKind::Let { .. } => {
                    return Err(MirBuildError::NotImplemented("let-else statements"));
                }
            }
        }

        let mut block_and = match &ast_block.expr {
            Some(expr) => self.expr_into_place(block, expr, place)?,
            None => {
                if place.local.ty.is_unit() {
                    self.push_assign_unit(&block, place, &source);
                }
                block.and_unit()
            }
        };

        for _ in 0..let_scope_count {
            block_and = self.pop_scope(block_and);
        }
        self.source_scopes.source_scope = outer_source_scope;

        Ok(block_and)
    }

    fn expr_into_pattern(
        &mut self,
        block: MirBasicBlockImpl,
        pattern: &ThirPat,
        initializer: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<()>> {
        match &pattern.kind {
            ThirPatKind::Binding {
                mode: ThirBindingMode::ByValue,
                variable,
                subpattern: None,
                ..
            } => {
                let place = self.storage_live_binding(&block, variable, &pattern.source, true)?;
                let block = self.expr_into_place(block, initializer, &place)?.block;
                let source = self.source_info(&pattern.source);
                block.push_fake_read(FakeReadCause::ForLet(None), place, source);
                self.schedule_drop_for_binding(variable, &pattern.source)?;
                Ok(block.and_unit())
            }
            _ => Err(MirBuildError::NotImplemented(
                "irrefutable destructuring patterns",
            )),
        }
    }

    fn schedule_drop_for_binding(
        &mut self,
        variable: &LocalVar,
        _span: &MirSpan,
    ) -> MirBuildResult<()> {
        let local = self.var_local(variable)?;
        if let Some(scope) = self.region_scope_tree.get_variable_scope(variable) {
            self.schedule_drop(&scope, &local, DropKind::Value)?;
        }
        Ok(())
    }

    fn storage_live_binding(
        &mut self,
        block: &MirBasicBlockImpl,
        variable: &LocalVar,
        source: &MirSpan,
        schedule_drop: bool,
    ) -> MirBuildResult<MirPlace> {
        let local = self.var_local(variable)?;
        block.push_storage_live(local.clone(), self.source_info(source));
        if schedule_drop && let Some(scope) = self.region_scope_tree.get_variable_scope(variable) {
            self.schedule_drop(&scope, &local, DropKind::Storage)?;
        }
        Ok(MirPlace::new(local, Vec::new()))
    }

    fn var_local(&self, variable: &LocalVar) -> MirBuildResult<MirLocal> {
        match self.var_indices.get(variable) {
            Some(MirLocalForNode::One(local)) => Ok(local.clone()),
            Some(MirLocalForNode::ForGuard { .. }) => {
                Err(MirBuildError::NotImplemented("bindings in match guards"))
            }
            None => Err(illegal_state(format!(
                "Could not find variable: {}",
                variable.name(self.db)
            ))),
        }
    }

    fn declare_bindings(
        &mut self,
        visibility_scope: Option<MirSourceScope>,
        scope_source: &MirSpan,
        pattern: &ThirPat,
        guard: Option<&ThirExpr>,
        match_place: Option<(Option<MirPlace>, MirSpan)>,
    ) -> MirBuildResult<Option<MirSourceScope>> {
        let mut actual_visibility_scope = visibility_scope;
        Self::visit_primary_bindings(
            pattern,
            &mut |mutability, name, mode, variable, span, ty| {
                let visibility_scope = match &actual_visibility_scope {
                    Some(scope) => scope.clone(),
                    None => {
                        let scope = self.source_scopes.new_source_scope(scope_source.clone());
                        actual_visibility_scope = Some(scope.clone());
                        scope
                    }
                };
                let source = self.source_info(span);
                self.declare_binding(
                    &source,
                    &visibility_scope,
                    mutability,
                    name,
                    mode,
                    variable,
                    ty,
                    match_place.clone(),
                    &pattern.source,
                );
                Ok(())
            },
        )?;
        if guard.is_some() {
            return Err(MirBuildError::NotImplemented("match guards"));
        }
        Ok(actual_visibility_scope)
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
        let debug_source = MirSourceInfo::new(source.span.clone(), visibility_scope.clone());
        let binding_mode = match mode {
            ThirBindingMode::ByValue => MirBindingMode::BindByValue(mutability),
            ThirBindingMode::ByRef { .. } => MirBindingMode::BindByReference(mutability),
        };
        let local_info = MirLocalInfo::User(MirClearCrossCrate::Set(MirBindingForm::Var(
            MirVarBindingForm::new(binding_mode, None, match_place, pattern_source.clone()),
        )));
        let local_for_arm_body = self.local_decls.new_local(
            mutability,
            false,
            Some(local_info),
            None,
            variable_ty.clone(),
            source.clone(),
        );
        self.var_debug_info.push(MirVarDebugInfo::new(
            name.into(),
            debug_source,
            Contents::Place(MirPlace::new(local_for_arm_body.clone(), Vec::new())),
            None,
        ));
        self.var_indices
            .insert(variable.clone(), MirLocalForNode::One(local_for_arm_body));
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
        match &pattern.kind {
            ThirPatKind::AscribeUserType => {
                Err(MirBuildError::NotImplemented("type ascription patterns"))
            }
            ThirPatKind::Binding {
                mutability,
                name,
                mode,
                variable,
                subpattern,
                is_primary,
                ..
            } => {
                if *is_primary {
                    action(
                        *mutability,
                        name,
                        mode,
                        variable,
                        &pattern.source,
                        &pattern.ty,
                    )?;
                }
                if let Some(subpattern) = subpattern {
                    Self::visit_primary_bindings(subpattern, action)?;
                }
                Ok(())
            }
            ThirPatKind::Const | ThirPatKind::Range | ThirPatKind::Wild => Ok(()),
            ThirPatKind::Deref { subpattern } => Self::visit_primary_bindings(subpattern, action),
            ThirPatKind::Slice => Err(MirBuildError::NotImplemented("slice patterns")),
            ThirPatKind::Leaf { subpatterns } | ThirPatKind::Variant { subpatterns, .. } => {
                for subpattern in subpatterns {
                    Self::visit_primary_bindings(&subpattern.pattern, action)?;
                }
                Ok(())
            }
            ThirPatKind::Array => Err(MirBuildError::NotImplemented("array patterns")),
            ThirPatKind::Or => Err(MirBuildError::NotImplemented("or-patterns")),
        }
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/as_rvalue.rs#L28
    fn to_local_rvalue(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<MirRvalue>> {
        let scope = self.scopes.topmost();
        self.to_rvalue(block, expr, &scope)
    }

    fn to_local_operand(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<MirOperand>> {
        let scope = self.scopes.topmost();
        self.to_operand(block, expr, Some(&scope), NeedsTemporary::Maybe)
    }

    fn to_local_call_operand(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
    ) -> MirBuildResult<BlockAnd<MirOperand>> {
        let scope = self.scopes.topmost();
        self.to_call_operand(block, expr, &scope)
    }

    fn to_call_operand(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        scope: &Scope,
    ) -> MirBuildResult<BlockAnd<MirOperand>> {
        if let ThirExprKind::Scope {
            region_scope,
            expr: inner,
        } = &expr.kind
        {
            return self.in_scope(Some(region_scope), |this| {
                this.to_call_operand(block, inner, scope)
            });
        }
        self.to_operand(block, expr, Some(scope), NeedsTemporary::Maybe)
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/as_rvalue.rs#L38
    fn to_rvalue(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        scope: &Scope,
    ) -> MirBuildResult<BlockAnd<MirRvalue>> {
        match &expr.kind {
            ThirExprKind::Scope {
                region_scope,
                expr: inner,
            } => self.in_scope(Some(region_scope), |this| {
                this.to_rvalue(block, inner, scope)
            }),
            ThirExprKind::Literal { .. }
            | ThirExprKind::NamedConst { .. }
            | ThirExprKind::NonHirLiteral
            | ThirExprKind::ZstLiteral
            | ThirExprKind::ConstParam
            | ThirExprKind::ConstBlock { .. }
            | ThirExprKind::StaticRef => {
                let constant = self.to_constant_thir_expr(expr)?;
                Ok(block.and(MirRvalue::Use(MirOperand::Constant(constant))))
            }
            ThirExprKind::Unary { op, arg } => {
                let operand = self.to_operand(block, arg, Some(scope), NeedsTemporary::No)?;
                let source = self.source_info(&expr.span);
                let operand = self.assert_no_neg_overflow(operand, expr, &expr.ty, &source)?;
                Ok(operand.map(|operand| MirRvalue::UnaryOpUse { op: *op, operand }))
            }
            ThirExprKind::Binary { op, left, right } => {
                let left = self.to_operand(block, left, Some(scope), NeedsTemporary::Maybe)?;
                let right = self.to_operand(left.block, right, Some(scope), NeedsTemporary::No)?;
                let operands = right.block.and((left.elem, right.elem));
                self.build_binary_op(operands, op, &expr.ty, &expr.span)
            }
            ThirExprKind::Array { fields } => {
                let element_type = match expr.ty.kind() {
                    TyKind::Array(array) => array.base.clone(),
                    _ => Ty::unknown(),
                };
                let BlockAnd {
                    block,
                    elem: operands,
                } = self.to_operands(block, fields, scope)?;
                Ok(block.and(MirRvalue::Aggregate {
                    operands,
                    kind: AggregateKind::Array { ty: element_type },
                }))
            }
            ThirExprKind::Repeat { value, count } => {
                if count.as_long() == Some(0) {
                    let source = self.source_info(&expr.span);
                    self.build_zero_repeat(block, value, Some(scope), &source)
                } else {
                    let operand = self.to_operand(block, value, Some(scope), NeedsTemporary::No)?;
                    Ok(operand.map(|operand| MirRvalue::Repeat {
                        operand,
                        count: count.clone(),
                    }))
                }
            }
            ThirExprKind::Tuple { fields } => {
                let BlockAnd {
                    block,
                    elem: operands,
                } = self.to_operands(block, fields, scope)?;
                Ok(block.and(MirRvalue::Aggregate {
                    operands,
                    kind: AggregateKind::Tuple,
                }))
            }
            ThirExprKind::Assign { .. } | ThirExprKind::AssignOp { .. } => {
                let block = self.statement_expr(block, expr, None)?.block;
                let unit = MirConstant::zero_sized(Ty::unit(), expr.span.clone());
                Ok(block.and(MirRvalue::Use(MirOperand::Constant(unit))))
            }
            ThirExprKind::Cast { source } => {
                let operand = self.to_operand(block, source, Some(scope), NeedsTemporary::No)?;
                let from_ty = MirCastTy::from(&source.ty);
                let cast_ty = MirCastTy::from(&expr.ty);
                let rvalue = MirRvalue::create_cast(
                    from_ty.as_ref(),
                    cast_ty.as_ref(),
                    operand.elem,
                    expr.ty.clone(),
                )?;
                Ok(operand.block.and(rvalue))
            }
            ThirExprKind::Yield
            | ThirExprKind::Block { .. }
            | ThirExprKind::Match { .. }
            | ThirExprKind::If { .. }
            | ThirExprKind::NeverToAny { .. }
            | ThirExprKind::Use { .. }
            | ThirExprKind::Borrow { .. }
            | ThirExprKind::AddressOf
            | ThirExprKind::Adt { .. }
            | ThirExprKind::Loop { .. }
            | ThirExprKind::Logical { .. }
            | ThirExprKind::Call { .. }
            | ThirExprKind::Field { .. }
            | ThirExprKind::Let { .. }
            | ThirExprKind::Deref { .. }
            | ThirExprKind::Index { .. }
            | ThirExprKind::VarRef { .. }
            | ThirExprKind::UpvarRef
            | ThirExprKind::Break { .. }
            | ThirExprKind::Continue { .. }
            | ThirExprKind::Return { .. }
            | ThirExprKind::InlineAsm
            | ThirExprKind::PlaceTypeAscription
            | ThirExprKind::ValueTypeAscription => Ok(self
                .to_operand(block, expr, Some(scope), NeedsTemporary::No)?
                .map(MirRvalue::Use)),
            ThirExprKind::Box => Err(MirBuildError::NotImplemented("box expressions")),
            ThirExprKind::Pointer => Err(MirBuildError::NotImplemented("pointer coercions")),
            ThirExprKind::Closure => Err(MirBuildError::NotImplemented("closures")),
            ThirExprKind::ThreadLocalRef => {
                Err(MirBuildError::NotImplemented("thread local references"))
            }
            ThirExprKind::OffsetOf => Err(MirBuildError::NotImplemented("offset_of")),
        }
    }

    /// Evaluates `exprs` into operands in order, for the fields of an aggregate.
    fn to_operands(
        &mut self,
        block: MirBasicBlockImpl,
        exprs: &[ThirExpr],
        scope: &Scope,
    ) -> MirBuildResult<BlockAnd<Vec<MirOperand>>> {
        let mut block = block;
        let mut operands = Vec::with_capacity(exprs.len());
        for expr in exprs {
            let operand = self.to_operand(block, expr, Some(scope), NeedsTemporary::Maybe)?;
            block = operand.block;
            operands.push(operand.elem);
        }
        Ok(block.and(operands))
    }

    fn build_zero_repeat(
        &mut self,
        block: MirBasicBlockImpl,
        value: &ThirExpr,
        scope: Option<&Scope>,
        outer_source_info: &MirSourceInfo,
    ) -> MirBuildResult<BlockAnd<MirRvalue>> {
        let mut block = block;
        match &value.kind {
            ThirExprKind::ConstBlock { .. }
            | ThirExprKind::Literal { .. }
            | ThirExprKind::NonHirLiteral
            | ThirExprKind::ZstLiteral
            | ThirExprKind::ConstParam
            | ThirExprKind::StaticRef
            | ThirExprKind::NamedConst { .. } => {
                // Repeating a const does nothing.
            }
            _ => {
                // For a non-const, we may need to generate an appropriate `Drop`.
                let operand = self.to_operand(block, value, scope, NeedsTemporary::No)?;
                block = operand.block;
                if let MirOperand::Move(to_drop) = operand.elem {
                    let success = self.basic_blocks.new(false);
                    block.terminate_with_drop(
                        to_drop,
                        success.clone(),
                        None,
                        Some(outer_source_info.clone()),
                    );
                    self.diverge_from(&block);
                    block = success;
                }
            }
        }
        Ok(block.and(MirRvalue::Aggregate {
            operands: Vec::new(),
            kind: AggregateKind::Array {
                ty: value.ty.clone(),
            },
        }))
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/stmt.rs#L11
    fn statement_expr(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        statement_scope: Option<&Scope>,
    ) -> MirBuildResult<BlockAnd<()>> {
        let source = self.source_info(&expr.span);
        match &expr.kind {
            ThirExprKind::Scope {
                region_scope,
                expr: inner,
            } => self.in_scope(Some(region_scope), |this| {
                this.statement_expr(block, inner, statement_scope)
            }),
            ThirExprKind::Continue { label } => self.break_scope(
                block,
                None,
                &BreakableTarget::Continue {
                    scope: label.clone(),
                },
                &source,
            ),
            ThirExprKind::Break { label, expr: value } => self.break_scope(
                block,
                value.as_deref(),
                &BreakableTarget::Break {
                    scope: label.clone(),
                },
                &source,
            ),
            ThirExprKind::Return { value } => {
                self.break_scope(block, value.as_deref(), &BreakableTarget::Return, &source)
            }
            ThirExprKind::Assign { left, right } => match &**left {
                ThirAssignee::Place(left) => {
                    let BlockAnd {
                        block,
                        elem: rvalue,
                    } = self.to_local_rvalue(block, right)?;
                    let BlockAnd { block, elem: place } = self.to_place(block, left)?;
                    Ok(self.assign(block, place, &left.ty, rvalue, source))
                }
                ThirAssignee::Wild => {
                    let scope = self.scopes.topmost();
                    let result = self.to_temp(block, right, Some(&scope), Mutability::Mutable)?;
                    Ok(result.block.and_unit())
                }
                ThirAssignee::Destructure(_) => {
                    // `(a, b) = rhs` is lowered like `{ let (lhs0, lhs1) = rhs; a = lhs0; b = lhs1; }`,
                    // with the parts of the temporary holding `rhs` in place of the bindings.
                    let scope = self.scopes.topmost();
                    let BlockAnd { block, elem: temp } =
                        self.to_temp(block, right, Some(&scope), Mutability::Mutable)?;
                    self.destructuring_assign(block, left, temp.into_place())
                }
            },
            ThirExprKind::AssignOp { op, left, right } => {
                let BlockAnd { block, elem: right } = self.to_local_operand(block, right)?;
                let BlockAnd { block, elem: place } = self.to_place(block, left)?;
                let operands = block.and((MirOperand::Copy(place.clone()), right));
                let result = self.build_binary_op(operands, op, &left.ty, &expr.span)?;
                result.block.push_assign(place, result.elem, source);
                Ok(result.block.and_unit())
            }
            _ => {
                let Some(statement_scope) = statement_scope else {
                    return Err(illegal_state(
                        "Should not call `statement_expr` on a general expression without a \
                         statement scope",
                    ));
                };
                if let ThirExprKind::Block { block: ast_block } = &expr.kind
                    && ast_block.expr.is_some()
                {
                    return Err(MirBuildError::NotImplemented(
                        "blocks with a tail expression in statement position",
                    ));
                }

                let result =
                    self.to_temp(block, expr, Some(statement_scope), Mutability::Immutable)?;
                Ok(result.block.and_unit())
            }
        }
    }

    /// Assigns the parts of `source` to the places of `assignee`, left to right.
    fn destructuring_assign(
        &mut self,
        block: MirBasicBlockImpl,
        assignee: &ThirAssignee,
        source: MirPlace,
    ) -> MirBuildResult<BlockAnd<()>> {
        match assignee {
            ThirAssignee::Wild => Ok(block.and_unit()),
            ThirAssignee::Place(target) => {
                let BlockAnd { block, elem: place } = self.to_place(block, target)?;
                let operand = self.consume_by_copy_or_move(source);
                let source_info = self.source_info(&target.span);
                Ok(self.assign(
                    block,
                    place,
                    &target.ty,
                    MirRvalue::Use(operand),
                    source_info,
                ))
            }
            ThirAssignee::Destructure(parts) => {
                let mut block = block;
                for part in parts {
                    let mut projections = source.projections.clone();
                    projections.push(match part.projection {
                        ThirAssigneeProjection::Field(field_index) => MirProjectionElem::Field {
                            field_index,
                            elem: part.ty.clone(),
                        },
                        ThirAssigneeProjection::ConstantIndex {
                            offset,
                            min_length,
                            from_end,
                        } => MirProjectionElem::ConstantIndex {
                            offset,
                            min_length,
                            from_end,
                        },
                    });
                    let part_place = MirPlace::new(source.local.clone(), projections);
                    block = self
                        .destructuring_assign(block, &part.assignee, part_place)?
                        .block;
                }
                Ok(block.and_unit())
            }
        }
    }

    /// Assigns `rvalue` to `place` of type `ty`, dropping the previous value first if needed.
    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/scope.rs#L1149
    fn assign(
        &mut self,
        block: MirBasicBlockImpl,
        place: MirPlace,
        ty: &Ty,
        rvalue: MirRvalue,
        source: MirSourceInfo,
    ) -> BlockAnd<()> {
        if !ty.needs_drop() {
            block.push_assign(place, rvalue, source);
            return block.and_unit();
        }
        let assign = self.basic_blocks.new(false);
        assign.push_assign(place.clone(), rvalue, source.clone());
        block.terminate_with_drop(place, assign.clone(), None, Some(source));
        self.diverge_from(&block);
        assign.and_unit()
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/scope.rs#L610
    fn break_scope(
        &mut self,
        block: MirBasicBlockImpl,
        value: Option<&ThirExpr>,
        target: &BreakableTarget,
        source: &MirSourceInfo,
    ) -> MirBuildResult<BlockAnd<()>> {
        let break_index = match target {
            BreakableTarget::Return => {
                let return_place = self.local_decls.return_place();
                match self.scopes.breakable_scope(0) {
                    Some(scope) if scope.break_destination == return_place => 0,
                    _ => return Err(illegal_state("`return` in item with no return scope")),
                }
            }
            BreakableTarget::Break { scope } | BreakableTarget::Continue { scope } => self
                .scopes
                .breakable_scope_index(scope)
                .ok_or_else(|| illegal_state("No enclosing breakable scope found"))?,
        };
        let breakable_scope = self
            .scopes
            .breakable_scope(break_index)
            .ok_or_else(|| illegal_state("No enclosing breakable scope found"))?;
        let breakable_region_scope = breakable_scope.scope.clone();
        let destination = match target {
            BreakableTarget::Continue { .. } => None,
            BreakableTarget::Break { .. } | BreakableTarget::Return => {
                Some(breakable_scope.break_destination.clone())
            }
        };

        let block = match (&destination, value) {
            (Some(destination), Some(value)) => {
                self.expr_into_place(block, value, destination)?.block
            }
            (Some(destination), None) => {
                self.push_assign_unit(&block, destination, source);
                block
            }
            (None, None) => block,
            (None, Some(_)) => {
                return Err(illegal_state("`continue` can't have a value"));
            }
        };

        let drops_to_schedule = self.drops_after(&breakable_region_scope);
        let breakable_scope = self
            .scopes
            .breakable_scope_mut(break_index)
            .ok_or_else(|| illegal_state("No enclosing breakable scope found"))?;
        let drops = match destination {
            Some(_) => &mut breakable_scope.break_drops,
            None => breakable_scope
                .continue_drops
                .as_mut()
                .ok_or_else(|| illegal_state("`continue` outside of a loop"))?,
        };
        let mut drop_node = drops.root;
        for drop in drops_to_schedule {
            drop_node = drops.add_drop(drop, drop_node);
        }
        drops.add_entry(block.clone(), drop_node);
        block.set_terminator_source(source.clone());
        Ok(self.basic_blocks.new(false).and_unit())
    }

    fn push_assign_unit(
        &mut self,
        block: &MirBasicBlockImpl,
        place: &MirPlace,
        source: &MirSourceInfo,
    ) {
        block.push_assign(
            place.clone(),
            MirRvalue::Use(MirOperand::Constant(MirConstant::zero_sized(
                Ty::unit(),
                source.span.clone(),
            ))),
            source.clone(),
        );
    }

    fn build_binary_op(
        &mut self,
        block_and: BlockAnd<(MirOperand, MirOperand)>,
        op: &BinaryOperator,
        ty: &Ty,
        span: &MirSpan,
    ) -> MirBuildResult<BlockAnd<MirRvalue>> {
        let BlockAnd {
            block,
            elem: (left, right),
        } = block_and;
        let source = self.source_info(span);
        let mir_op = op
            .to_mir()
            .ok_or_else(|| illegal_state(format!("{op:?} cannot be a MIR operator")))?;

        if self.check_overflow
            && let BinaryOperator::Arithmetic(arithmetic_op) = *op
            && arithmetic_op.is_checkable()
            && ty.is_integral()
        {
            let result_ty = Ty::from(TyTuple::new(vec![ty.clone(), Ty::bool()]));
            let result_place = self
                .local_decls
                .new_local(
                    Mutability::Mutable,
                    false,
                    None,
                    None,
                    result_ty,
                    self.outermost_source_info(span),
                )
                .into_place();
            let value = result_place.make_field(0, ty.clone());
            let overflow = result_place.make_field(1, Ty::bool());
            let block = block.push_assign(
                result_place,
                MirRvalue::CheckedBinaryOpUse {
                    op: mir_op,
                    left: left.to_copy(),
                    right: right.to_copy(),
                },
                source,
            );
            let block = self.assert(
                &block,
                MirOperand::Move(overflow),
                false,
                span,
                MirAssertKind::Overflow {
                    op: arithmetic_op,
                    left,
                    right,
                },
            );
            return Ok(block.and(MirRvalue::Use(MirOperand::Move(value))));
        }

        let arithmetic_op = match *op {
            BinaryOperator::Arithmetic(op @ (ArithmeticOp::Div | ArithmeticOp::Rem))
                if ty.is_integral() =>
            {
                op
            }
            _ => {
                return Ok(block.and(MirRvalue::BinaryOpUse {
                    op: mir_op,
                    left,
                    right,
                }));
            }
        };

        let zero_assert = if arithmetic_op == ArithmeticOp::Div {
            MirAssertKind::DivisionByZero(left.to_copy())
        } else {
            MirAssertKind::ReminderByZero(left.to_copy())
        };
        let overflow_assert = MirAssertKind::Overflow {
            op: arithmetic_op,
            left: left.to_copy(),
            right: right.to_copy(),
        };

        let is_zero = self
            .local_decls
            .new_local(
                Mutability::Mutable,
                false,
                None,
                None,
                Ty::bool(),
                self.outermost_source_info(span),
            )
            .into_place();
        let zero = MirOperand::Constant(self.to_constant_long(0, ty, span));
        block.push_assign(
            is_zero.clone(),
            MirRvalue::BinaryOpUse {
                op: MirBinaryOperator::Equality(EqualityOp::Eq),
                left: right.to_copy(),
                right: zero,
            },
            source.clone(),
        );
        let block = self.assert(&block, MirOperand::Move(is_zero), false, span, zero_assert);
        let block_and = block.and((left.clone(), right.clone()));
        Ok(self
            .assert_div_overflow(block_and, ty, overflow_assert, &source)?
            .map(|()| MirRvalue::BinaryOpUse {
                op: mir_op,
                left,
                right,
            }))
    }

    fn assert_div_overflow(
        &mut self,
        block_and: BlockAnd<(MirOperand, MirOperand)>,
        ty: &Ty,
        assert: MirAssertKind,
        source: &MirSourceInfo,
    ) -> MirBuildResult<BlockAnd<()>> {
        if !ty.is_signed() {
            return Ok(block_and.map(|_| ()));
        }
        let BlockAnd {
            block,
            elem: (left, right),
        } = block_and;
        let TyKind::Integer(integer, _) = ty.kind() else {
            return Err(illegal_state(
                "Division overflow check of a non-integer type",
            ));
        };
        let neg_one = MirOperand::Constant(self.to_constant_long(-1, ty, &source.span));
        let min =
            MirOperand::Constant(self.to_constant_long(integer.min_value(), ty, &source.span));

        let is_neg_one = self.new_bool_local(source);
        let is_min = self.new_bool_local(source);
        let overflow = self.new_bool_local(source);

        let block = block
            .push_assign(
                is_neg_one.clone(),
                MirRvalue::BinaryOpUse {
                    op: MirBinaryOperator::Equality(EqualityOp::Eq),
                    left: right.to_copy(),
                    right: neg_one,
                },
                source.clone(),
            )
            .push_assign(
                is_min.clone(),
                MirRvalue::BinaryOpUse {
                    op: MirBinaryOperator::Equality(EqualityOp::Eq),
                    left: left.to_copy(),
                    right: min,
                },
                source.clone(),
            )
            .push_assign(
                overflow.clone(),
                MirRvalue::BinaryOpUse {
                    op: MirBinaryOperator::Arithmetic(ArithmeticOp::BitAnd),
                    left: MirOperand::Move(is_neg_one),
                    right: MirOperand::Move(is_min),
                },
                source.clone(),
            );
        let block = self.assert(
            &block,
            MirOperand::Move(overflow),
            false,
            &source.span,
            assert,
        );
        Ok(block.and_unit())
    }

    fn assert_no_neg_overflow(
        &mut self,
        block_and: BlockAnd<MirOperand>,
        kind: &ThirExpr,
        type_: &Ty,
        source: &MirSourceInfo,
    ) -> MirBuildResult<BlockAnd<MirOperand>> {
        let is_negation = matches!(
            kind.kind,
            ThirExprKind::Unary {
                op: UnaryOperator::Minus,
                ..
            }
        );
        let needs_assertion = self.check_overflow && is_negation && type_.is_signed();
        if !needs_assertion {
            return Ok(block_and);
        }
        let TyKind::Integer(integer, _) = type_.kind() else {
            return Err(illegal_state(
                "Negation overflow check of a non-integer type",
            ));
        };
        let BlockAnd {
            block,
            elem: operand,
        } = block_and;
        let is_min = self.new_bool_local(source);
        let min = self.to_constant_long(integer.min_value(), type_, &source.span);
        let eq = MirRvalue::BinaryOpUse {
            op: MirBinaryOperator::Equality(EqualityOp::Eq),
            left: operand.to_copy(),
            right: MirOperand::Constant(min),
        };
        let block = block.push_assign(is_min.clone(), eq, source.clone());
        let block = self.assert(
            &block,
            MirOperand::Move(is_min),
            false,
            &source.span,
            MirAssertKind::OverflowNeg(operand.to_copy()),
        );
        Ok(block.and(operand))
    }

    fn new_bool_local(&mut self, source: &MirSourceInfo) -> MirPlace {
        self.local_decls
            .new_local(
                Mutability::Mutable,
                false,
                None,
                None,
                Ty::bool(),
                source.clone(),
            )
            .into_place()
    }

    fn local_scope(&self) -> Scope {
        self.scopes.topmost()
    }

    fn in_scope<T>(
        &mut self,
        scope: Option<&Scope>,
        body: impl FnOnce(&mut Self) -> MirBuildResult<BlockAnd<T>>,
    ) -> MirBuildResult<BlockAnd<T>> {
        let source_scope = self.source_scopes.source_scope.clone();
        if let Some(scope) = scope {
            self.push_scope(scope);
        }
        let mut result = body(self)?;
        if scope.is_some() {
            result = self.pop_scope(result);
        }
        self.source_scopes.source_scope = source_scope;
        Ok(result)
    }

    fn in_if_then_scope<T>(
        &mut self,
        scope: &Scope,
        source: &MirSpan,
        body: impl FnOnce(&mut Self) -> MirBuildResult<BlockAnd<T>>,
    ) -> MirBuildResult<BlockAnd<MirBasicBlockImpl>> {
        let previous_scope = self
            .scopes
            .if_then_scope
            .replace(IfThenScope::new(scope.clone(), DropTree::new()));
        let then_block = body(self)?.block;
        let mut if_then_scope = mem::replace(&mut self.scopes.if_then_scope, previous_scope)
            .ok_or_else(|| illegal_state("The if-then scope has been lost"))?;
        let else_block = match self.build_exit_tree(
            &mut if_then_scope.else_drops,
            &if_then_scope.scope,
            source,
            None,
        ) {
            Some(else_block) => else_block.block,
            None => self.basic_blocks.new(false),
        };
        Ok(then_block.and(else_block))
    }

    fn in_breakable_scope(
        &mut self,
        loop_block: Option<MirBasicBlockImpl>,
        break_destination: &MirPlace,
        span: &MirSpan,
        action: impl FnOnce(&mut Self) -> MirBuildResult<Option<BlockAnd<()>>>,
    ) -> MirBuildResult<BlockAnd<()>> {
        let region_scope = self.scopes.topmost();
        let scope = BreakableScope::new(
            region_scope.clone(),
            break_destination.clone(),
            DropTree::new(),
            loop_block.as_ref().map(|_| DropTree::new()),
        );
        self.scopes.push_breakable(scope);
        let normal_exit_block = action(self)?;
        let mut scope = self
            .scopes
            .pop_breakable()
            .ok_or_else(|| illegal_state("The breakable scope has been lost"))?;
        let break_block = self.build_exit_tree(&mut scope.break_drops, &region_scope, span, None);
        if let Some(continue_drops) = &mut scope.continue_drops {
            self.build_exit_tree(continue_drops, &region_scope, span, loop_block);
        }
        match (normal_exit_block, break_block) {
            (Some(normal_exit_block), None) => Ok(normal_exit_block),
            (None, Some(break_block)) => Ok(break_block),
            (Some(normal_exit_block), Some(break_block)) => {
                let target = self.basic_blocks.new(false);
                let source = self.source_info(span);
                normal_exit_block
                    .block
                    .terminate_with_goto(target.clone(), Some(source.clone()));
                break_block
                    .block
                    .terminate_with_goto(target.clone(), Some(source));
                Ok(target.and_unit())
            }
            (None, None) => Ok(self.basic_blocks.new(false).and_unit()),
        }
    }

    fn build_exit_tree(
        &mut self,
        drops: &mut DropTree,
        _else_scope: &Scope,
        _source: &MirSpan,
        continue_block: Option<MirBasicBlockImpl>,
    ) -> Option<BlockAnd<()>> {
        let blocks = drops.build_mir(ExitScopes::new(&mut self.basic_blocks), continue_block);
        blocks
            .get(&drops.root)
            .map(|block| block.clone().and_unit())
    }

    fn push_scope(&mut self, region_scope: &Scope) {
        self.scopes.push(MirScope::new(
            self.source_scopes.source_scope.clone(),
            region_scope.clone(),
        ));
    }

    fn pop_scope<T>(&mut self, block_and: BlockAnd<T>) -> BlockAnd<T> {
        match self.scopes.pop() {
            Some(scope) => self.build_drops(block_and, &scope),
            None => {
                tracing::error!("Popping a scope from an empty scope stack");
                block_and
            }
        }
    }

    fn build_drops<T>(&mut self, block_and: BlockAnd<T>, scope: &MirScope) -> BlockAnd<T> {
        for drop in scope.reversed_drops() {
            match drop.kind {
                DropKind::Value => {}
                DropKind::Storage => {
                    block_and
                        .block
                        .push_storage_dead(drop.local.clone(), drop.source.clone());
                }
            }
        }
        block_and
    }

    fn assert(
        &mut self,
        block: &MirBasicBlockImpl,
        cond: MirOperand,
        expected: bool,
        span: &MirSpan,
        msg: MirAssertKind,
    ) -> MirBasicBlockImpl {
        let success_block = self.basic_blocks.new(false);
        block.terminate_with_assert(
            cond,
            expected,
            success_block.clone(),
            Some(self.source_info(span)),
            msg,
        );
        self.diverge_from(block);
        success_block
    }

    fn diverge_from(&mut self, block: &MirBasicBlockImpl) {
        let next_drop = self.diverge_cleanup();
        self.scopes.unwind_drops.add_entry(block.clone(), next_drop);
    }

    fn diverge_cleanup(&mut self) -> DropNode {
        let target = self.scopes.topmost();
        self.diverge_cleanup_with_target(&target)
    }

    fn diverge_cleanup_with_target(&mut self, target: &Scope) -> DropNode {
        let root = self.scopes.unwind_drops.root;
        let Some(target_index) = self.scopes.scope_index(target) else {
            return root;
        };
        let (drop, scope_index) = self
            .scopes
            .scopes(false)
            .take(target_index + 1)
            .enumerate()
            .filter_map(|(index, scope)| scope.cached_unwind_drop().map(|drop| (drop, index)))
            .last()
            .unwrap_or((root, 0));

        if scope_index > target_index {
            return drop;
        }

        for scope in self
            .scopes
            .scopes_mut(false)
            .take(target_index + 1)
            .skip(scope_index)
        {
            scope.set_cached_unwind_drop(drop);
        }

        drop
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/as_operand.rs#L100
    fn to_operand(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        scope: Option<&Scope>,
        needs_temporary: NeedsTemporary,
    ) -> MirBuildResult<BlockAnd<MirOperand>> {
        if let ThirExprKind::Scope {
            region_scope,
            expr: inner,
        } = &expr.kind
        {
            return self.in_scope(Some(region_scope), |this| {
                this.to_operand(block, inner, scope, needs_temporary)
            });
        }

        match MirCategory::of(expr) {
            Some(MirCategory::Constant)
                if needs_temporary == NeedsTemporary::No || !expr.ty.needs_drop() =>
            {
                let constant = self.to_constant_thir_expr(expr)?;
                Ok(block.and(MirOperand::Constant(constant)))
            }
            Some(MirCategory::Constant | MirCategory::Place | MirCategory::Rvalue(_)) => Ok(self
                .to_temp(block, expr, scope, Mutability::Mutable)?
                .map(|local| MirOperand::Move(MirPlace::new(local, Vec::new())))),
            None => Err(illegal_state("An expression without a category")),
        }
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/as_temp.rs#L13
    fn to_temp(
        &mut self,
        block: MirBasicBlockImpl,
        expr: &ThirExpr,
        temp_lifetime: Option<&Scope>,
        mutability: Mutability,
    ) -> MirBuildResult<BlockAnd<MirLocal>> {
        if let ThirExprKind::Scope {
            region_scope,
            expr: inner,
        } = &expr.kind
        {
            return self.in_scope(Some(region_scope), |this| {
                this.to_temp(block, inner, temp_lifetime, mutability)
            });
        }
        let source = self.outermost_source_info(&expr.span);
        let local_place = self
            .local_decls
            .new_local(mutability, false, None, None, expr.ty.clone(), source)
            .into_place();
        let local = local_place.local.clone();
        let source = self.source_info(&expr.span);
        match &expr.kind {
            ThirExprKind::Break { .. }
            | ThirExprKind::Continue { .. }
            | ThirExprKind::Return { .. } => {}
            ThirExprKind::Block { block: ast_block }
                if ast_block.expr.is_none() && expr.ty.is_never() => {}
            _ => {
                block.push_storage_live(local.clone(), source);
                if let Some(temp_lifetime) = temp_lifetime {
                    self.schedule_drop(temp_lifetime, &local, DropKind::Storage)?;
                }
            }
        }

        if let Some(temp_lifetime) = temp_lifetime {
            self.schedule_drop(temp_lifetime, &local, DropKind::Value)?;
        }

        Ok(self
            .expr_into_place(block, expr, &local_place)?
            .map(|()| local))
    }

    fn schedule_drop(
        &mut self,
        region_scope: &Scope,
        local: &MirLocal,
        drop_kind: DropKind,
    ) -> MirBuildResult<()> {
        let needs_drop = match drop_kind {
            DropKind::Value => {
                if !local.ty.needs_drop() {
                    return Ok(());
                }
                true
            }
            DropKind::Storage => false,
        };

        for scope in self.scopes.scopes_mut(true) {
            if needs_drop {
                scope.invalidate_caches();
            }
            if scope.region_scope == *region_scope {
                let source_info = MirSourceInfo::new(
                    UtilsScopeExt::span(region_scope).end_point(),
                    scope.source_scope.clone(),
                );
                scope.add_drop(building::Drop::new(local.clone(), drop_kind, source_info));
                return Ok(());
            }
        }

        Err(illegal_state("Corresponding scope is not found"))
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/as_constant.rs#L20
    fn to_constant_thir_expr(&self, expr: &ThirExpr) -> MirBuildResult<MirConstant> {
        match &expr.kind {
            ThirExprKind::Literal { literal, neg } => {
                if let Some(value) = literal.integer_value(self.db)
                    && expr.ty.is_integral()
                {
                    let value = if *neg { value.wrapping_neg() } else { value };
                    Ok(self.to_constant_long(value, &expr.ty, &expr.span))
                } else if let Some(value) = literal.boolean_value(self.db)
                    && let TyKind::Bool(_) = expr.ty.kind()
                {
                    Ok(self.to_constant_boolean(value, &expr.ty, &expr.span))
                } else {
                    Err(MirBuildError::NotImplemented(
                        "constants of this literal kind",
                    ))
                }
            }
            ThirExprKind::NonHirLiteral => {
                Err(MirBuildError::NotImplemented("non-HIR literal constants"))
            }
            ThirExprKind::ZstLiteral => {
                Ok(MirConstant::zero_sized(expr.ty.clone(), expr.span.clone()))
            }
            ThirExprKind::NamedConst { def } => Ok(MirConstant::unevaluated(
                def.clone(),
                expr.ty.clone(),
                expr.span.clone(),
            )),
            ThirExprKind::ConstParam => {
                Err(MirBuildError::NotImplemented("const parameter constants"))
            }
            ThirExprKind::ConstBlock { block } => Ok(MirConstant::inline_const(
                block.clone(),
                expr.ty.clone(),
                expr.span.clone(),
            )),
            ThirExprKind::StaticRef => Err(MirBuildError::NotImplemented("static references")),
            _ => Err(illegal_state(format!(
                "expression is not a valid constant: {expr:?}"
            ))),
        }
    }

    fn to_constant_boolean(&self, bool: bool, ty: &Ty, source: &MirSpan) -> MirConstant {
        self.to_constant_long(i64::from(bool), ty, source)
    }

    fn to_constant_long(&self, value: i64, ty: &Ty, source: &MirSpan) -> MirConstant {
        MirConstant::value(
            MirConstValue::Scalar(MirScalar::Int(MirScalarInt::new(value, 0))),
            ty.clone(),
            source.clone(),
        )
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
