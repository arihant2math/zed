//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/thir/Mirror.kt

use std::sync::Arc;

use rover_base::cancel::check_canceled_current;
use rover_cargo::project::workspace::PackageOrigin;
use rover_cargo::util::AutoInjectedCrates;
use rover_db::RoverDb;
use rover_syntax::ast_traits::{AstChildren, AstNode};
use rover_syntax::generated::nodes::{
    RsBinaryExpr, RsBlock, RsCallExpr, RsEnumItem, RsEnumVariant, RsExpr, RsFieldDecl,
    RsFieldsOwner, RsFormatMacroArg, RsLetExpr, RsLitExpr, RsMacroCall, RsMatchArm, RsMethodCall,
    RsNamedFieldDecl, RsPathExpr, RsRangeExpr, RsStmt, RsStructLiteralField, RsTraitItem,
    RsValueArgumentList,
};
use rover_syntax::ptr::NodeKey;

use crate::mir::UtilsPsiElementExt;
use crate::mir::schemas::{MirArm, MirBorrowKind, MirBorrowKindExt, MirSpan};
use crate::psi::element::{
    AnyRsElement, AnyRsInferenceContextOwner, FromPsiNode, PsiElement, PsiNode,
};
use crate::psi::ext::AnyRsFieldsOwner;
use crate::psi::ext::*;
use crate::resolve::KnownItemsRsElementExt;
use crate::resolve::impl_lookup::ImplLookup;
use crate::thir::{
    FieldExpr, LocalVar, MirVariantIndex, ThirAssignee, ThirAssigneePart, ThirAssigneeProjection,
    ThirBlock, ThirError, ThirExpr, ThirExprKind, ThirPat, ThirStatement, ThirStatementKind,
};
use crate::types::consts::const_::Const;
use crate::types::infer::{
    Adjustment, AdjustmentKind, RsInferenceData, RsInferenceResult,
    TypeInferenceWalkerRsFunctionExt,
};
use crate::types::regions::{Scope, ScopeTree, get_region_scope_tree};
use crate::types::trait_ref::TraitRef;
use crate::types::ty::{
    AnyRsStructOrEnumItemElement, Mutability, Ty, TyInfer, TyKind, TyReference,
};
use crate::types::{
    ExtensionsRsExprExt, ExtensionsRsInferenceContextOwnerExt, ExtensionsRsStructLiteralFieldExt,
    RvalueScopes, resolve_rvalue_scopes,
};

pub type MirDiscriminant = i64;

pub struct MirrorContext<'db> {
    pub db: &'db RoverDb,
    pub region_scope_tree: ScopeTree,
    inference_result: Arc<RsInferenceResult>,
    rvalue_scopes: RvalueScopes,
    adjustment_span: Option<(PsiNode<RsExpr>, MirSpan)>,
}

impl<'db> MirrorContext<'db> {
    pub fn new(db: &'db RoverDb, context_owner: &AnyRsInferenceContextOwner) -> MirrorContext<'db> {
        let region_scope_tree = get_region_scope_tree(db, context_owner);
        let inference_result = context_owner.self_inference_result(db);
        let rvalue_scopes = resolve_rvalue_scopes(db, &region_scope_tree);
        MirrorContext {
            db,
            region_scope_tree,
            inference_result,
            rvalue_scopes,
            adjustment_span: None,
        }
    }

    pub fn mirror_block(
        &mut self,
        block: &PsiNode<RsBlock>,
        ty: Ty,
        span: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        let mirrored = self.mirror_rs_block(block, ty, span.clone())?;
        self.complete_mirroring(&element_of(block), mirrored, &[], span)
    }

    pub fn mirror_expr(
        &mut self,
        expr: &PsiNode<RsExpr>,
        span: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        check_canceled_current();
        let mirrored = self.mirror_unadjusted(expr, span.clone())?;
        let adjustments = expr.adjustments(self.db);
        self.complete_mirroring(&element_of(expr), mirrored, &adjustments, span)
    }

    /// Special case because of field shorthands.
    fn mirror_rs_struct_literal_field(
        &mut self,
        field: &PsiNode<RsStructLiteralField>,
    ) -> Result<ThirExpr, ThirError> {
        let db = self.db;
        // `Foo { a: 0 }`
        if let Some(expr) = field.syntax_node(db).expr().map(PsiNode::new) {
            return self.mirror_expr(&expr, expr.as_span());
        }

        // `Foo { a }`
        let span = field.as_span();
        let mirrored =
            self.convert_rs_struct_literal_field(field, field.type_(db), span.clone())?;
        let adjustments = field.adjustments(db);
        self.complete_mirroring(&element_of(field), mirrored, &adjustments, span)
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/thir/cx/expr.rs#L36
    fn complete_mirroring(
        &mut self,
        element: &AnyRsElement,
        mirrored: ThirExpr,
        adjustments: &[Adjustment],
        span: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        // Now apply adjustments, if any.
        let adjustment_span = self
            .adjustment_span
            .as_ref()
            .filter(|(expr, _)| expr.node_key() == element.node_key())
            .map(|(_, span)| span.clone());
        let adjustment_span = adjustment_span.unwrap_or_else(|| mirrored.span.clone());

        let adjusted = if matches!(element, AnyRsElement::BreakExpr(_)) {
            self.apply_adjustment(
                element,
                mirrored,
                &Adjustment::never_to_any(Ty::unit()),
                adjustment_span,
            )?
        } else {
            adjustments.iter().try_fold(mirrored, |thir, adjustment| {
                self.apply_adjustment(element, thir, adjustment, adjustment_span.clone())
            })?
        };

        // Next, wrap this up in the expr's scope.
        let span_element = span_element(&span)?;
        let ty = adjusted.ty.clone();
        let temp_lifetime = adjusted.temp_lifetime.clone();
        let mut expr = ThirExpr::new(
            ThirExprKind::Scope {
                region_scope: Scope::Node(span_element.clone()),
                expr: Box::new(adjusted),
            },
            ty,
            span.clone(),
        )
        .with_lifetime(temp_lifetime);

        // Finally, create a destruction scope, if any.
        if let Some(region_scope) = self.region_scope_tree.get_destruction_scope(&span_element) {
            let ty = expr.ty.clone();
            let temp_lifetime = expr.temp_lifetime.clone();
            expr = ThirExpr::new(
                ThirExprKind::Scope {
                    region_scope,
                    expr: Box::new(expr),
                },
                ty,
                span,
            )
            .with_lifetime(temp_lifetime);
        }

        Ok(expr)
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/thir/cx/expr.rs#L265
    fn mirror_unadjusted(
        &mut self,
        expr: &PsiNode<RsExpr>,
        span: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        let db = self.db;
        let ty = expr.type_(db);
        let temp_lifetime = self
            .rvalue_scopes
            .temporary_scope(&self.region_scope_tree, expr);
        let mirrored = match expr.syntax_node(db) {
            RsExpr::ParenExpr(paren) => {
                let inner = PsiNode::new(paren)
                    .expr(db)
                    .ok_or_else(|| malformed("Could not get expr of paren expression"))?;
                self.mirror_expr(&inner, span)?
            }

            RsExpr::CallExpr(call) => {
                let call = PsiNode::new(call);
                let callee = call
                    .expr(db)
                    .ok_or_else(|| malformed("Could not get callee of call expression"))?;
                let argument_exprs = value_arguments(
                    call.syntax_node(db).value_argument_list(),
                    "Could not get arguments of call expression",
                )?;
                let arguments = self.mirror_exprs(&argument_exprs)?;

                // tuple-struct constructor
                if let Some(path) = callee.cast::<RsPathExpr>()
                    && let Some(resolved) =
                        resolve_path_expr(db, &path).and_then(|it| it.cast::<AnyRsFieldsOwner>())
                    && crate::psi::ext::RsFieldsOwner::tuple_fields(&resolved, db).is_some()
                {
                    let (definition, variant_index) =
                        get_definition_and_variant_index(db, &resolved)?;
                    let fields = arguments
                        .into_iter()
                        .enumerate()
                        .map(|(name, expr)| FieldExpr { name, expr })
                        .collect();
                    return Ok(ThirExpr::new(
                        ThirExprKind::Adt {
                            definition,
                            variant_index,
                            fields,
                            base: None,
                        },
                        ty,
                        span,
                    ));
                }

                let fn_ty = callee.type_(db);
                let mut callee = self.mirror_expr(&callee, callee.as_span())?;
                if let Some((kind, mutability)) = overloaded_call_borrow_kind(db, &call, &callee.ty)
                {
                    let temp_lifetime = callee.temp_lifetime.clone();
                    let ty = Ty::from(TyReference::new(callee.ty.clone(), mutability));
                    let span = callee.span.clone();
                    callee = ThirExpr::new(
                        ThirExprKind::Borrow {
                            kind,
                            arg: Box::new(callee),
                        },
                        ty,
                        span,
                    )
                    .with_lifetime(temp_lifetime);
                }
                ThirExpr::new(
                    ThirExprKind::Call {
                        fn_ty,
                        callee: Box::new(callee),
                        args: arguments,
                        from_call: true,
                    },
                    ty,
                    span,
                )
            }

            RsExpr::UnaryExpr(unary) => {
                let unary = PsiNode::new(unary);
                let operand = unary.expr(db);
                match unary.operator_type(db) {
                    UnaryOperator::Minus => {
                        let operand = operand
                            .ok_or_else(|| malformed("Could not get expr of unary operator"))?;
                        match unwrap_paren_exprs(db, &operand).cast::<RsLitExpr>() {
                            Some(literal) => ThirExpr::new(
                                ThirExprKind::Literal { literal, neg: true },
                                ty,
                                span,
                            ),
                            None => {
                                let arg = self.mirror_expr(&operand, operand.as_span())?;
                                ThirExpr::new(
                                    ThirExprKind::Unary {
                                        op: UnaryOperator::Minus,
                                        arg: Box::new(arg),
                                    },
                                    ty,
                                    span,
                                )
                            }
                        }
                    }
                    UnaryOperator::Not => {
                        let arg = self.mirror_operand(
                            operand.as_ref(),
                            "Could not get expr of unary operator",
                        )?;
                        ThirExpr::new(
                            ThirExprKind::Unary {
                                op: UnaryOperator::Not,
                                arg: Box::new(arg),
                            },
                            ty,
                            span,
                        )
                    }
                    op @ (UnaryOperator::Ref | UnaryOperator::RefMut) => {
                        let kind = borrow_kind(if op == UnaryOperator::Ref {
                            Mutability::Immutable
                        } else {
                            Mutability::Mutable
                        });
                        let arg =
                            self.mirror_operand(operand.as_ref(), "Could not get expr of borrow")?;
                        ThirExpr::new(
                            ThirExprKind::Borrow {
                                kind,
                                arg: Box::new(arg),
                            },
                            ty,
                            span,
                        )
                    }
                    UnaryOperator::Deref => {
                        let arg =
                            self.mirror_operand(operand.as_ref(), "Could not get expr of deref")?;
                        if self.inference_result.is_overloaded_operator(expr) {
                            return Err(unsupported("overloaded dereference"));
                        }
                        ThirExpr::new(ThirExprKind::Deref { arg: Box::new(arg) }, ty, span)
                    }
                    op @ (UnaryOperator::Box
                    | UnaryOperator::RawRefConst
                    | UnaryOperator::RawRefMut) => {
                        return Err(unsupported(format!("Unsupported unary operator: {op:?}")));
                    }
                }
            }

            RsExpr::LitExpr(literal) => ThirExpr::new(
                ThirExprKind::Literal {
                    literal: PsiNode::new(literal),
                    neg: false,
                },
                ty,
                span,
            ),

            RsExpr::BinaryExpr(binary) => {
                let binary = PsiNode::new(binary);
                let operator = binary
                    .binary_op(db)
                    .ok_or_else(|| malformed("Could not get operator of binary expression"))?
                    .operator_type(db);
                let left = binary.left(db);
                let right = binary.right(db);
                match operator {
                    BinaryOperator::Arithmetic(_)
                    | BinaryOperator::Bool(BoolOp::Comparison(_) | BoolOp::Equality(_)) => {
                        let (left, right) = self.mirror_binary_operands(
                            left,
                            right,
                            "Could not get rhs of arithmetic operator",
                        )?;
                        ThirExpr::new(
                            ThirExprKind::Binary {
                                op: operator,
                                left,
                                right,
                            },
                            ty,
                            span,
                        )
                    }
                    BinaryOperator::Bool(BoolOp::Logic(op)) => {
                        let (left, right) = self.mirror_binary_operands(
                            left,
                            right,
                            "Could not get rhs of logical operator",
                        )?;
                        ThirExpr::new(ThirExprKind::Logical { op, left, right }, ty, span)
                    }
                    BinaryOperator::Assignment(AssignmentOp::Eq) => {
                        let left =
                            left.ok_or_else(|| malformed("Could not get lhs of binary operator"))?;
                        let right =
                            self.mirror_operand(right.as_ref(), "Could not get rhs of assignment")?;
                        let left = self.mirror_assignee(&left, &right.ty)?;
                        ThirExpr::new(
                            ThirExprKind::Assign {
                                left: Box::new(left),
                                right: Box::new(right),
                            },
                            ty,
                            span,
                        )
                    }
                    BinaryOperator::Assignment(AssignmentOp::ArithmeticAssignment(op)) => {
                        let (left, right) = self.mirror_binary_operands(
                            left,
                            right,
                            "Could not get rhs of assignment",
                        )?;
                        ThirExpr::new(
                            ThirExprKind::AssignOp {
                                op: op.non_assign_equivalent(),
                                left,
                                right,
                            },
                            ty,
                            span,
                        )
                    }
                }
            }

            RsExpr::BlockExpr(block_expr) if block_expr.const_().is_some() => ThirExpr::new(
                ThirExprKind::ConstBlock {
                    block: PsiNode::new(block_expr),
                },
                ty,
                span,
            ),

            RsExpr::BlockExpr(block_expr) => {
                let block = PsiNode::new(block_expr)
                    .block(db)
                    .ok_or_else(|| malformed("Could not get block of block expression"))?;
                let block = self.mirror_block_body(&block, span.clone())?;
                ThirExpr::new(
                    ThirExprKind::Block {
                        block: Box::new(block),
                    },
                    ty,
                    span,
                )
            }

            RsExpr::IfExpr(if_expr) => {
                let then_block = PsiNode::new(if_expr.clone())
                    .block(db)
                    .ok_or_else(|| malformed("Can't get then block of if expr"))?;
                let cond = if_expr
                    .condition()
                    .and_then(|it| it.expr())
                    .map(PsiNode::new)
                    .ok_or_else(|| malformed("Can't get condition of if expr"))?;
                let cond = self.convert_cond(&cond)?;
                let then = self.mirror_rs_block(&then_block, ty.clone(), then_block.as_span())?;
                let else_ = match if_expr
                    .else_branch()
                    .and_then(|it| it.block())
                    .map(PsiNode::new)
                {
                    Some(block) => Some(Box::new(self.mirror_rs_block(
                        &block,
                        ty.clone(),
                        block.as_span(),
                    )?)),
                    None => None,
                };
                ThirExpr::new(
                    ThirExprKind::If {
                        if_then_scope: Scope::IfThen(then_block),
                        cond: Box::new(cond),
                        then: Box::new(then),
                        else_,
                    },
                    ty,
                    span,
                )
            }

            RsExpr::UnitExpr(_) => {
                ThirExpr::new(ThirExprKind::Tuple { fields: Vec::new() }, ty, span)
            }

            RsExpr::TupleExpr(tuple) => {
                let exprs: Vec<_> = tuple.expr_list().map(PsiNode::new).collect();
                let fields = self.mirror_exprs(&exprs)?;
                ThirExpr::new(ThirExprKind::Tuple { fields }, ty, span)
            }

            RsExpr::DotExpr(dot) => {
                let receiver = PsiNode::new(dot.clone())
                    .expr(db)
                    .ok_or_else(|| malformed("Could not get receiver of dot expr"))?;
                if let Some(field_lookup) = dot.field_lookup() {
                    let field_index = match field_lookup.integer_literal() {
                        None => {
                            let field = PsiNode::new(field_lookup)
                                .reference(db)
                                .and_then(|it| it.resolve(db))
                                .and_then(|it| it.cast::<AnyRsFieldDecl>())
                                .ok_or_else(|| malformed("Unexpected resolve result"))?;
                            let owner = field
                                .owner(db)
                                .ok_or_else(|| malformed("Can't find owner for field"))?;
                            index_of_field_decl(db, &owner, &field)
                                .ok_or_else(|| malformed("Can't find field"))?
                        }
                        Some(integer_literal) => integer_literal
                            .text()
                            .parse::<usize>()
                            .map_err(|_| malformed("Invalid field integer literal"))?,
                    };
                    let receiver = self.mirror_expr(&receiver, receiver.as_span())?;
                    ThirExpr::new(
                        ThirExprKind::Field {
                            expr: Box::new(receiver),
                            field_index,
                        },
                        ty,
                        span,
                    )
                } else if let Some(method_call) = dot.method_call() {
                    let method_call = PsiNode::new(method_call);
                    let old_adjustment_span = self
                        .adjustment_span
                        .replace((receiver.clone(), span.clone()));
                    let callee_and_args =
                        self.mirror_method_call(&method_call, &receiver, temp_lifetime.clone());
                    self.adjustment_span = old_adjustment_span;
                    let (callee, args) = callee_and_args?;
                    ThirExpr::new(
                        ThirExprKind::Call {
                            fn_ty: callee.ty.clone(),
                            callee: Box::new(callee),
                            args,
                            from_call: true,
                        },
                        ty,
                        span,
                    )
                } else {
                    return Err(malformed("Invalid dot expr"));
                }
            }

            RsExpr::LoopExpr(loop_expr) => {
                // The compiler forces the type of the body to be unit.
                let block_ty = Ty::unit();
                let nested_temp_lifetime = self
                    .rvalue_scopes
                    .temporary_scope(&self.region_scope_tree, expr);
                let block = PsiNode::new(loop_expr)
                    .block(db)
                    .ok_or_else(|| malformed("Could not find body of loop"))?;
                let block = self.mirror_block_body(&block, span.clone())?;
                let source = block.source.clone();
                let body = ThirExpr::new(
                    ThirExprKind::Block {
                        block: Box::new(block),
                    },
                    block_ty,
                    source,
                )
                .with_lifetime(nested_temp_lifetime);
                ThirExpr::new(
                    ThirExprKind::Loop {
                        body: Box::new(body),
                    },
                    ty,
                    span,
                )
            }

            // We desugar: `'label: while $cond $body` into:
            //
            // ```
            // 'label: loop {
            //   if { let _t = $cond; _t } {
            //     $body
            //   }
            //   else {
            //     break;
            //   }
            // }
            // ```
            //
            // Wrap in a construct equivalent to `{ let _t = $cond; _t }` to preserve drop
            // semantics since `while $cond { ... }` does not let temporaries live outside of
            // `cond`.
            RsExpr::WhileExpr(while_expr) => {
                let cond = while_expr
                    .condition()
                    .and_then(|it| it.expr())
                    .map(PsiNode::new)
                    .ok_or_else(|| malformed("Can't get condition of while loop"))?;
                let cond = self.convert_cond(&cond)?;
                let body = PsiNode::new(while_expr)
                    .block(db)
                    .ok_or_else(|| malformed("Could not find body of loop"))?;
                let then_block = self.mirror_block_body(&body, span.clone())?;
                let lifetime = self
                    .rvalue_scopes
                    .temporary_scope(&self.region_scope_tree, expr);
                let then_source = then_block.source.clone();
                let then_expr = ThirExpr::new(
                    ThirExprKind::Block {
                        block: Box::new(then_block),
                    },
                    ty.clone(),
                    then_source,
                )
                .with_lifetime(lifetime);

                let loop_element = span_element(&span)?;
                let break_expr = ThirExpr::new(
                    ThirExprKind::Break {
                        label: Scope::Node(loop_element.clone()),
                        expr: None,
                    },
                    Ty::never(),
                    span.clone(),
                );
                let break_span = break_expr.span.clone();
                let break_lifetime = break_expr.temp_lifetime.clone();
                let break_expr = ThirExpr::new(
                    ThirExprKind::NeverToAny {
                        span_expr: Box::new(break_expr),
                    },
                    ty.clone(),
                    break_span,
                )
                .with_lifetime(break_lifetime);
                let break_statement = ThirStatement::new(
                    None,
                    ThirStatementKind::Expr {
                        scope: Scope::Node(loop_element.clone()),
                        expr: break_expr,
                    },
                );
                let else_block = ThirBlock {
                    region_scope: Scope::Node(loop_element),
                    destruction_scope: None,
                    statements: vec![break_statement],
                    expr: None,
                    source: span.clone(),
                };
                let else_expr = ThirExpr::new(
                    ThirExprKind::Block {
                        block: Box::new(else_block),
                    },
                    Ty::never(),
                    span.clone(),
                );
                let else_ty = else_expr.ty.clone();
                let else_span = else_expr.span.clone();
                let else_lifetime = else_expr.temp_lifetime.clone();
                let else_expr = ThirExpr::new(
                    ThirExprKind::NeverToAny {
                        span_expr: Box::new(else_expr),
                    },
                    else_ty,
                    else_span,
                )
                .with_lifetime(else_lifetime);

                let if_expr = ThirExpr::new(
                    ThirExprKind::If {
                        if_then_scope: Scope::IfThen(body),
                        cond: Box::new(cond),
                        then: Box::new(then_expr),
                        else_: Some(Box::new(else_expr)),
                    },
                    ty.clone(),
                    span.clone(),
                );
                ThirExpr::new(
                    ThirExprKind::Loop {
                        body: Box::new(if_expr),
                    },
                    ty,
                    span,
                )
            }

            RsExpr::BreakExpr(break_expr) => {
                let break_expr = PsiNode::new(break_expr);
                let target = loop_target(db, &break_expr)?;
                let value = match break_expr.expr(db) {
                    Some(value) => Some(Box::new(self.mirror_expr(&value, value.as_span())?)),
                    None => None,
                };
                ThirExpr::new(
                    ThirExprKind::Break {
                        label: Scope::Node(target),
                        expr: value,
                    },
                    ty,
                    span,
                )
            }

            RsExpr::ContExpr(cont_expr) => {
                let target = loop_target(db, &PsiNode::new(cont_expr))?;
                ThirExpr::new(
                    ThirExprKind::Continue {
                        label: Scope::Node(target),
                    },
                    ty,
                    span,
                )
            }

            RsExpr::RetExpr(ret_expr) => {
                let value = match PsiNode::new(ret_expr).syntax_node(db).expr() {
                    Some(value) => {
                        let value = PsiNode::new(value);
                        Some(Box::new(self.mirror_expr(&value, value.as_span())?))
                    }
                    None => None,
                };
                ThirExpr::new(ThirExprKind::Return { value }, ty, span)
            }

            RsExpr::PathExpr(path) => self.convert_rs_path_expr(&PsiNode::new(path), ty, span)?,

            RsExpr::ArrayExpr(array) => {
                let array = PsiNode::new(array);
                let count = match ty.kind() {
                    TyKind::Array(array_ty) => array_ty.const_.clone(),
                    _ => Const::unknown(),
                };
                if let Some(elements) = array.array_elements(db) {
                    let fields = self.mirror_exprs(&elements)?;
                    ThirExpr::new(ThirExprKind::Array { fields }, ty, span)
                } else if let (Some(initializer), Some(_)) =
                    (array.initializer(db), array.size_expr(db))
                {
                    let value = self.mirror_expr(&initializer, initializer.as_span())?;
                    ThirExpr::new(
                        ThirExprKind::Repeat {
                            value: Box::new(value),
                            count,
                        },
                        ty,
                        span,
                    )
                } else {
                    return Err(malformed("Incomplete array expr"));
                }
            }

            RsExpr::StructLiteral(literal) => {
                let TyKind::Adt(adt) = ty.kind() else {
                    return Err(malformed("Unexpected type for struct literal"));
                };
                let item = adt.item.clone();
                let body = literal
                    .struct_literal_body()
                    .ok_or_else(|| malformed("Could not get body of struct literal"))?;
                if body.expr().is_some() {
                    return Err(unsupported("functional record update syntax"));
                }
                let field_literals: Vec<_> =
                    body.struct_literal_field_list().map(PsiNode::new).collect();
                match item {
                    AnyRsStructOrEnumItemElement::StructItem(struct_item) => {
                        let fields =
                            self.field_refs(&field_literals, &struct_item.named_fields(db))?;
                        ThirExpr::new(
                            ThirExprKind::Adt {
                                definition: struct_item.into(),
                                variant_index: 0,
                                fields,
                                base: None,
                            },
                            ty,
                            span,
                        )
                    }
                    AnyRsStructOrEnumItemElement::EnumItem(enum_item) => {
                        let variant = PsiNode::new(literal)
                            .path(db)
                            .and_then(|path| path.reference(db))
                            .and_then(|it| it.resolve(db))
                            .and_then(|it| it.cast::<PsiNode<RsEnumVariant>>())
                            .ok_or_else(|| malformed("Unexpected resolve result"))?;
                        let fields = self.field_refs(&field_literals, &variant.named_fields(db))?;
                        let variant_index = enum_item
                            .index_of_variant(db, &variant)
                            .ok_or_else(|| malformed("Can't find enum variant"))?;
                        ThirExpr::new(
                            ThirExprKind::Adt {
                                definition: enum_item.into(),
                                variant_index,
                                fields,
                                base: None,
                            },
                            ty,
                            span,
                        )
                    }
                }
            }

            RsExpr::IndexExpr(index_expr) => {
                let index_expr = PsiNode::new(index_expr);
                let container = index_expr.container_expr(db);
                let lhs = self.mirror_expr(&container, container.as_span())?;
                let index =
                    self.mirror_operand(index_expr.index_expr(db).as_ref(), "Could not get index")?;
                if self.inference_result.is_overloaded_operator(expr) {
                    // The container is already borrowed by its adjustments.
                    let mutability = match lhs.ty.kind() {
                        TyKind::Reference(reference) => reference.mutability,
                        _ => Mutability::Immutable,
                    };
                    let fn_ty = match mutability {
                        Mutability::Mutable => {
                            self.operator_method_ty(&index_expr, "index_mut", "index_mut")
                        }
                        Mutability::Immutable => {
                            self.operator_method_ty(&index_expr, "index", "index")
                        }
                    };
                    overloaded_place(
                        fn_ty,
                        ty,
                        mutability,
                        vec![lhs, index],
                        span,
                        temp_lifetime.clone(),
                    )
                } else {
                    ThirExpr::new(
                        ThirExprKind::Index {
                            lhs: Box::new(lhs),
                            index: Box::new(index),
                        },
                        ty,
                        span,
                    )
                }
            }

            RsExpr::RangeExpr(range) => {
                let range = PsiNode::new(range);
                let known_items = range.known_items(db);
                let exprs: Vec<_> = range
                    .syntax_node(db)
                    .expr_list()
                    .map(PsiNode::new)
                    .collect();
                if range.is_inclusive(db) {
                    let function = known_items
                        .range_inclusive_new(db)
                        .ok_or_else(|| malformed("Can't find lang item"))?;
                    let fn_ty = Ty::from(function.type_(db));
                    let callee =
                        ThirExpr::new(ThirExprKind::ZstLiteral, fn_ty.clone(), span.clone());
                    let args = self.mirror_exprs(&exprs)?;
                    ThirExpr::new(
                        ThirExprKind::Call {
                            fn_ty,
                            callee: Box::new(callee),
                            args,
                            from_call: true,
                        },
                        ty,
                        span,
                    )
                } else {
                    let definition = known_items
                        .range(db)
                        .ok_or_else(|| malformed("Can't find lang item"))?;
                    let fields = self
                        .mirror_exprs(&exprs)?
                        .into_iter()
                        .enumerate()
                        .map(|(name, expr)| FieldExpr { name, expr })
                        .collect();
                    ThirExpr::new(
                        ThirExprKind::Adt {
                            definition,
                            variant_index: 0,
                            fields,
                            base: None,
                        },
                        ty,
                        span,
                    )
                }
            }

            RsExpr::MatchExpr(match_expr) => {
                let match_expr = PsiNode::new(match_expr);
                let scrutinee =
                    self.mirror_operand(match_expr.expr(db).as_ref(), "match without expr")?;
                let arms = match_expr
                    .arms(db)
                    .iter()
                    .map(|arm| self.convert_arm(arm))
                    .collect::<Result<Vec<_>, _>>()?;
                ThirExpr::new(
                    ThirExprKind::Match {
                        expr: Box::new(scrutinee),
                        arms,
                    },
                    ty,
                    span,
                )
            }

            RsExpr::LetExpr(let_expr) => {
                let pat = let_expr
                    .pat()
                    .map(PsiNode::new)
                    .ok_or_else(|| malformed("let expr without pattern"))?;
                let pat = ThirPat::from_rs_pat(db, &pat)?;
                let initializer = self.mirror_operand(
                    PsiNode::new(let_expr).expr(db).as_ref(),
                    "let expr without initializer",
                )?;
                ThirExpr::new(
                    ThirExprKind::Let {
                        pat,
                        expr: Box::new(initializer),
                    },
                    ty,
                    span,
                )
            }

            RsExpr::CastExpr(cast) => {
                let cast = PsiNode::new(cast);
                let source_expr = cast
                    .expr(db)
                    .ok_or_else(|| malformed("Could not get expr of cast expression"))?;
                self.mirror_expr_cast(
                    &source_expr,
                    temp_lifetime.clone(),
                    expr.as_span(),
                    ty,
                    span,
                )?
            }

            RsExpr::MacroExpr(macro_expr) => {
                let macro_call = PsiNode::new(macro_expr)
                    .macro_call(db)
                    .ok_or_else(|| malformed("Macro expression without a macro call"))?;
                self.mirror_builtin_macro(&macro_call, ty, span)?
            }

            _ => {
                return Err(unsupported(format!(
                    "Not implemented for {:?}",
                    expr.kind()
                )));
            }
        };
        Ok(mirrored.with_lifetime(temp_lifetime))
    }

    /// Lowers a condition (i.e. `cond` in `if cond` or `while cond`), wrapping it in a terminating
    /// scope so that temporaries created in the condition don't live beyond it.
    fn convert_cond(&mut self, cond: &PsiNode<RsExpr>) -> Result<ThirExpr, ThirError> {
        let db = self.db;
        // We have to take special care for `let` exprs in the condition, e.g. in `if let pat = val`
        // or `if foo && let pat = val`, as we _do_ want `val` to live beyond the condition in this
        // case.
        //
        // In order to maintain the drop behavior for the non `let` parts of the condition, we
        // still wrap them in terminating scopes, e.g. `if foo && let pat = val` essentially gets
        // transformed into `if { let _t = foo; _t } && let pat = val`
        if let Some(binary) = cond.cast::<RsBinaryExpr>()
            && has_let_expr(db, cond)
        {
            let left = binary
                .left(db)
                .ok_or_else(|| malformed("Binary expression without left operand"))?;
            let left = self.convert_cond(&left)?;
            let right = binary
                .right(db)
                .ok_or_else(|| malformed("Binary expression without right operand"))?;
            let right = self.convert_cond(&right)?;
            let left = Box::new(left);
            let right = Box::new(right);
            let kind = match binary
                .binary_op(db)
                .ok_or_else(|| malformed("Binary expression without operator"))?
                .operator_type(db)
            {
                BinaryOperator::Bool(BoolOp::Logic(op)) => {
                    if !cond.is_at_least_edition_2024(db) {
                        return Err(unsupported("let chains before edition 2024"));
                    }
                    ThirExprKind::Logical { op, left, right }
                }
                op => ThirExprKind::Binary { op, left, right },
            };
            return Ok(ThirExpr::new(kind, cond.type_(db), cond.as_span()));
        }
        if cond.cast::<RsLetExpr>().is_some() {
            return self.mirror_expr(cond, cond.as_span());
        }
        let expr = self.mirror_expr(cond, cond.as_span())?;
        let ty = expr.ty.clone();
        let span = expr.span.clone();
        let temp_lifetime = expr.temp_lifetime.clone();
        Ok(ThirExpr::new(
            ThirExprKind::Use {
                source: Box::new(expr),
            },
            ty,
            span,
        )
        .with_lifetime(temp_lifetime))
    }

    fn method_callee(
        &self,
        call: &PsiNode<RsMethodCall>,
        span: MirSpan,
        temp_lifetime: Option<Scope>,
    ) -> Result<ThirExpr, ThirError> {
        let ty = self
            .inference_result
            .get_resolved_method_type(call)
            .ok_or_else(|| malformed("Could not resolve method"))?;
        Ok(ThirExpr::new(ThirExprKind::ZstLiteral, ty, span).with_lifetime(temp_lifetime))
    }

    fn mirror_expr_cast(
        &mut self,
        source_expr: &PsiNode<RsExpr>,
        _temp_lifetime: Option<Scope>,
        _span: MirSpan,
        expr_ty: Ty,
        expr_span: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        let source = self.mirror_expr(source_expr, source_expr.as_span())?;
        Ok(ThirExpr::new(
            ThirExprKind::Cast {
                source: Box::new(source),
            },
            expr_ty,
            expr_span,
        ))
    }

    fn convert_arm(&mut self, arm: &PsiNode<RsMatchArm>) -> Result<MirArm, ThirError> {
        let db = self.db;
        let node = arm.syntax_node(db);
        let pat = node
            .pat()
            .map(PsiNode::new)
            .ok_or_else(|| malformed("match arm without pattern"))?;
        let pattern = ThirPat::from_rs_pat(db, &pat)?;
        if node.match_arm_guard().is_some() {
            return Err(unsupported("match arm guards"));
        }
        let body = node
            .expr()
            .map(PsiNode::new)
            .ok_or_else(|| malformed("match arm without body"))?;
        let body = self.mirror_expr(&body, body.as_span())?;
        Ok(MirArm::new(
            pattern,
            None,
            body,
            Scope::Node(element_of(arm)),
            arm.as_span(),
        ))
    }

    fn field_refs(
        &mut self,
        field_literals: &[PsiNode<RsStructLiteralField>],
        field_declarations: &[PsiNode<RsNamedFieldDecl>],
    ) -> Result<Vec<FieldExpr>, ThirError> {
        let db = self.db;
        field_literals
            .iter()
            .map(|field| {
                let declaration = field
                    .resolve_to_declaration(db)
                    .ok_or_else(|| malformed("Could not resolve RsStructLiteralField"))?;
                let name = field_declarations
                    .iter()
                    .position(|it| it.node_key() == declaration.node_key())
                    .ok_or_else(|| malformed("Can't find RsFieldDecl for RsStructLiteralField"))?;
                let expr = self.mirror_rs_struct_literal_field(field)?;
                Ok(FieldExpr { name, expr })
            })
            .collect()
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/thir/cx/expr.rs#L881
    fn convert_rs_path_expr(
        &mut self,
        path: &PsiNode<RsPathExpr>,
        ty: Ty,
        source: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        let resolved = resolve_path_expr(self.db, path)
            .ok_or_else(|| malformed("Could not resolve RsPathExpr"))?;
        self.convert_rs_element(&resolved, ty, source)
    }

    fn convert_rs_struct_literal_field(
        &mut self,
        field: &PsiNode<RsStructLiteralField>,
        ty: Ty,
        source: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        let resolved = field
            .resolve_to_binding(self.db)
            .ok_or_else(|| malformed("Could not resolve RsStructLiteralField"))?;
        self.convert_rs_element(&element_of(&resolved), ty, source)
    }

    fn convert_rs_element(
        &mut self,
        resolved: &AnyRsElement,
        ty: Ty,
        source: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        let db = self.db;
        let kind = match resolved {
            // TODO: captured values are not yet handled
            AnyRsElement::PatBinding(binding) => ThirExprKind::VarRef {
                local: LocalVar::FromPatBinding(binding.clone()),
            },
            AnyRsElement::StructItem(_) | AnyRsElement::EnumVariant(_) => {
                let owner = resolved
                    .cast::<AnyRsFieldsOwner>()
                    .expect("invariant: structs and enum variants are fields owners");
                if !owner.is_fieldless(db) {
                    return Err(malformed("Path to a struct or variant with fields"));
                }
                let (definition, variant_index) = get_definition_and_variant_index(db, &owner)?;
                ThirExprKind::Adt {
                    definition,
                    variant_index,
                    fields: Vec::new(),
                    base: None,
                }
            }
            AnyRsElement::Function(_) => ThirExprKind::ZstLiteral,
            AnyRsElement::Constant(constant) => {
                if !constant.is_const(db) {
                    return Err(unsupported("references to statics"));
                }
                ThirExprKind::NamedConst {
                    def: constant.clone(),
                }
            }
            _ => {
                return Err(unsupported(format!(
                    "path resolved to {:?}",
                    resolved.kind()
                )));
            }
        };
        Ok(ThirExpr::new(kind, ty, source))
    }

    fn mirror_rs_block(
        &mut self,
        block: &PsiNode<RsBlock>,
        ty: Ty,
        source: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        let thir_block = self.mirror_block_body(block, source)?;
        Ok(ThirExpr::new(
            ThirExprKind::Block {
                block: Box::new(thir_block),
            },
            ty,
            block.as_span(),
        ))
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/thir/cx/block.rs#L12
    fn mirror_block_body(
        &mut self,
        block: &PsiNode<RsBlock>,
        source: MirSpan,
    ) -> Result<ThirBlock, ThirError> {
        let stmts_and_tail_expr = block.expanded_stmts_and_tail_expr(self.db);
        let (stmts, expr) = &*stmts_and_tail_expr;
        let region_scope = Scope::Node(span_element(&source)?);
        let destruction_scope = self
            .region_scope_tree
            .get_destruction_scope(&element_of(block));
        let statements = self.mirror_rs_stmts(stmts, block)?;
        let expr = match expr {
            Some(expr) => Some(self.mirror_expr(expr, expr.as_span())?),
            None => None,
        };
        Ok(ThirBlock {
            region_scope,
            destruction_scope,
            statements,
            expr,
            source: block.as_span(),
        })
    }

    fn mirror_rs_stmts(
        &mut self,
        statements: &[PsiNode<RsStmt>],
        block: &PsiNode<RsBlock>,
    ) -> Result<Vec<ThirStatement>, ThirError> {
        let db = self.db;
        statements
            .iter()
            .map(|stmt| {
                let destruction_scope = self
                    .region_scope_tree
                    .get_destruction_scope(&element_of(stmt));
                let kind = match stmt.syntax_node(db) {
                    RsStmt::LetDecl(let_decl) => {
                        let let_decl = PsiNode::new(let_decl);
                        let pat = let_decl
                            .syntax_node(db)
                            .pat()
                            .map(PsiNode::new)
                            .ok_or_else(|| malformed("Could not find pattern"))?;
                        // TODO: pattern can be changed if user type is provided
                        let pattern = ThirPat::from_rs_pat(db, &pat)?;
                        let initializer = match let_decl.expr(db) {
                            Some(expr) => Some(self.mirror_expr(&expr, expr.as_span())?),
                            None => None,
                        };
                        ThirStatementKind::Let {
                            remainder_scope: Scope::Remainder {
                                element: block.clone(),
                                let_decl: let_decl.clone(),
                            },
                            init_scope: Scope::Node(element_of(&let_decl)),
                            pattern,
                            initializer,
                            // TODO: `let ... else { ... }`
                            else_block: None,
                        }
                    }
                    RsStmt::ExprStmt(expr_stmt) => {
                        let expr_stmt = PsiNode::new(expr_stmt);
                        let expr = expr_stmt.expr(db).ok_or_else(|| {
                            malformed("Could not get expr of expression statement")
                        })?;
                        ThirStatementKind::Expr {
                            scope: Scope::Node(element_of(&expr_stmt)),
                            expr: self.mirror_expr(&expr, expr.as_span())?,
                        }
                    }
                    RsStmt::EmptyStmt(_) => return Err(unsupported("empty statements")),
                };
                Ok(ThirStatement::new(destruction_scope, kind))
            })
            .collect()
    }

    /// The type of the method `name` of the operator trait with the lang item `lang_item`.
    fn operator_method_ty(&self, context: &impl RsElement, lang_item: &str, name: &str) -> Ty {
        let db = self.db;
        context
            .known_items(db)
            .find_lang_item::<PsiNode<RsTraitItem>>(db, lang_item, AutoInjectedCrates::CORE)
            .and_then(|trait_| {
                trait_
                    .expanded_members(db)
                    .functions()
                    .into_iter()
                    .find(|function| function.name(db).as_deref() == Some(name))
            })
            .map_or_else(Ty::unknown, |function| Ty::from(function.type_(db)))
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/thir/cx/expr.rs#L99
    fn apply_adjustment(
        &self,
        psi_expr: &AnyRsElement,
        thir_expr: ThirExpr,
        adjustment: &Adjustment,
        span: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        let temp_lifetime = thir_expr.temp_lifetime.clone();
        let target = adjustment.target.clone();
        let adjusted = match &adjustment.kind {
            AdjustmentKind::NeverToAny => ThirExpr::new(
                ThirExprKind::NeverToAny {
                    span_expr: Box::new(thir_expr),
                },
                target,
                span,
            ),
            AdjustmentKind::BorrowReference { mutability, .. } => ThirExpr::new(
                ThirExprKind::Borrow {
                    kind: mutability.to_borrow_kind(),
                    arg: Box::new(thir_expr),
                },
                target,
                span,
            ),
            AdjustmentKind::Deref {
                overloaded: Some(mutability),
            } => {
                let borrowed = TyReference::new(thir_expr.ty.clone(), *mutability);
                let borrow = ThirExpr::new(
                    ThirExprKind::Borrow {
                        kind: borrow_kind(*mutability),
                        arg: Box::new(thir_expr),
                    },
                    Ty::from(borrowed),
                    span.clone(),
                )
                .with_lifetime(temp_lifetime.clone());
                let fn_ty = match mutability {
                    Mutability::Mutable => {
                        self.operator_method_ty(psi_expr, "deref_mut", "deref_mut")
                    }
                    Mutability::Immutable => self.operator_method_ty(psi_expr, "deref", "deref"),
                };
                overloaded_place(
                    fn_ty,
                    target,
                    *mutability,
                    vec![borrow],
                    span,
                    temp_lifetime.clone(),
                )
            }
            AdjustmentKind::Deref { overloaded: None } => ThirExpr::new(
                ThirExprKind::Deref {
                    arg: Box::new(thir_expr),
                },
                target,
                span,
            ),
            kind @ (AdjustmentKind::BorrowPointer { .. }
            | AdjustmentKind::MutToConstPointer
            | AdjustmentKind::Unsize
            | AdjustmentKind::ClosureFnPointer
            | AdjustmentKind::ReifyFnPointer
            | AdjustmentKind::UnsafeFnPointer) => {
                return Err(unsupported(format!("{kind:?} adjustment")));
            }
        };
        Ok(adjusted.with_lifetime(temp_lifetime))
    }

    /// A call of a macro of the standard library that the type inference handles without
    /// expanding it. `dbg!(expr)` is its argument, and the formatting and assertion macros are
    /// calls taking their arguments by reference, the way `format_args!` uses them.
    fn mirror_builtin_macro(
        &mut self,
        macro_call: &PsiNode<RsMacroCall>,
        ty: Ty,
        span: MirSpan,
    ) -> Result<ThirExpr, ThirError> {
        let db = self.db;
        let definition = macro_call.resolve_to_macro(db);
        if definition.is_some_and(|it| it.containing_crate(db).origin() != PackageOrigin::Stdlib) {
            return Err(unsupported("calls of user-defined macros"));
        }
        let syntax = macro_call.syntax_node(db);
        if let Some(argument) = syntax.expr_macro_argument() {
            if macro_call.macro_name(db) != "dbg" {
                return Err(unsupported("expression macros other than `dbg!`"));
            }
            let argument = argument
                .expr()
                .map(PsiNode::new)
                .ok_or_else(|| malformed("`dbg!` without an argument"))?;
            return self.mirror_expr(&argument, argument.as_span());
        }

        // Literals, notably the format strings, are skipped: they can't be moved or borrowed.
        let format_args = |list: AstChildren<RsFormatMacroArg>| {
            list.filter_map(|arg| arg.expr())
                .filter(|expr| !matches!(expr, RsExpr::LitExpr(_)))
                .collect::<Vec<_>>()
        };
        let mut args = Vec::new();
        if let Some(argument) = syntax.format_macro_argument() {
            for arg in format_args(argument.format_macro_arg_list()) {
                args.push(self.mirror_macro_argument_by_ref(Some(arg))?);
            }
        } else if let Some(argument) = syntax.assert_macro_argument() {
            let first = argument.expr();
            match macro_call.macro_name(db).as_str() {
                "assert" | "debug_assert" => {
                    let condition = first.map(PsiNode::new);
                    args.push(
                        self.mirror_operand(condition.as_ref(), "Assertion without a condition")?,
                    );
                }
                _ => {
                    if !matches!(first, Some(RsExpr::LitExpr(_))) {
                        args.push(self.mirror_macro_argument_by_ref(first)?);
                    }
                }
            }
            for arg in format_args(argument.format_macro_arg_list()) {
                args.push(self.mirror_macro_argument_by_ref(Some(arg))?);
            }
        } else {
            return Err(unsupported(format!(
                "macro `{}!`",
                macro_call.macro_name(db)
            )));
        }

        let fn_ty = Ty::unknown();
        let callee = ThirExpr::new(ThirExprKind::ZstLiteral, fn_ty.clone(), span.clone());
        Ok(ThirExpr::new(
            ThirExprKind::Call {
                fn_ty,
                callee: Box::new(callee),
                args,
                from_call: true,
            },
            ty,
            span,
        ))
    }

    /// `&arg` for an argument of a formatting or assertion macro.
    fn mirror_macro_argument_by_ref(&mut self, arg: Option<RsExpr>) -> Result<ThirExpr, ThirError> {
        let arg = arg
            .map(PsiNode::new)
            .ok_or_else(|| malformed("Macro argument without an expression"))?;
        let span = arg.as_span();
        let mirrored = self.mirror_expr(&arg, span.clone())?;
        let ty = Ty::from(TyReference::new(mirrored.ty.clone(), Mutability::Immutable));
        let temp_lifetime = mirrored.temp_lifetime.clone();
        Ok(ThirExpr::new(
            ThirExprKind::Borrow {
                kind: MirBorrowKind::Shared,
                arg: Box::new(mirrored),
            },
            ty,
            span,
        )
        .with_lifetime(temp_lifetime))
    }

    /// The left-hand side `expr` of an assignment of a value of type `ty`.
    fn mirror_assignee(
        &mut self,
        expr: &PsiNode<RsExpr>,
        ty: &Ty,
    ) -> Result<ThirAssignee, ThirError> {
        let db = self.db;
        match expr.syntax_node(db) {
            RsExpr::ParenExpr(paren) => {
                let inner = PsiNode::new(paren)
                    .expr(db)
                    .ok_or_else(|| malformed("Could not get expr of paren expression"))?;
                self.mirror_assignee(&inner, ty)
            }
            RsExpr::UnderscoreExpr(_) => Ok(ThirAssignee::Wild),
            RsExpr::TupleExpr(tuple) => {
                let TyKind::Tuple(tuple_ty) = ty.kind() else {
                    return Err(malformed("Destructuring assignment of a non-tuple"));
                };
                let elements: Vec<_> = tuple.expr_list().map(PsiNode::new).collect();
                let indices = assignee_indices(db, &elements, tuple_ty.types.len())?;
                let parts = elements
                    .iter()
                    .zip(indices)
                    .filter_map(|(element, index)| Some((element, index?)))
                    .map(|(element, index)| {
                        let ty = tuple_ty.types[index].clone();
                        let assignee = self.mirror_assignee(element, &ty)?;
                        Ok(ThirAssigneePart {
                            projection: ThirAssigneeProjection::Field(index),
                            ty,
                            assignee,
                        })
                    })
                    .collect::<Result<_, ThirError>>()?;
                Ok(ThirAssignee::Destructure(parts))
            }
            RsExpr::CallExpr(call) => {
                let call = PsiNode::new(call);
                let owner = call
                    .expr(db)
                    .and_then(|callee| callee.cast::<RsPathExpr>())
                    .and_then(|path| resolve_path_expr(db, &path))
                    .and_then(|it| it.cast::<AnyRsFieldsOwner>())
                    .filter(|owner| {
                        crate::psi::ext::RsFieldsOwner::tuple_fields(owner, db).is_some()
                    });
                let Some(owner) = owner else {
                    return Ok(ThirAssignee::Place(Box::new(
                        self.mirror_expr(expr, expr.as_span())?,
                    )));
                };
                if !matches!(owner, AnyRsFieldsOwner::StructItem(_)) {
                    return Err(unsupported("destructuring assignment of an enum variant"));
                }
                let arguments = value_arguments(
                    call.syntax_node(db).value_argument_list(),
                    "Could not get arguments of call expression",
                )?;
                let field_count = owner.positional_fields(db).len();
                let indices = assignee_indices(db, &arguments, field_count)?;
                let parts = arguments
                    .iter()
                    .zip(indices)
                    .filter_map(|(argument, index)| Some((argument, index?)))
                    .map(|(argument, index)| {
                        let ty = argument.type_(db);
                        let assignee = self.mirror_assignee(argument, &ty)?;
                        Ok(ThirAssigneePart {
                            projection: ThirAssigneeProjection::Field(index),
                            ty,
                            assignee,
                        })
                    })
                    .collect::<Result<_, ThirError>>()?;
                Ok(ThirAssignee::Destructure(parts))
            }
            RsExpr::StructLiteral(literal) => {
                let TyKind::Adt(adt) = ty.kind() else {
                    return Err(malformed("Unexpected type for struct literal"));
                };
                let AnyRsStructOrEnumItemElement::StructItem(struct_item) = &adt.item else {
                    return Err(unsupported("destructuring assignment of an enum variant"));
                };
                let body = literal
                    .struct_literal_body()
                    .ok_or_else(|| malformed("Could not get body of struct literal"))?;
                if body.expr().is_some() {
                    return Err(malformed("Base expression in an assignee struct literal"));
                }
                let declarations = struct_item.named_fields(db);
                let parts = body
                    .struct_literal_field_list()
                    .map(PsiNode::new)
                    .map(|field| {
                        let declaration = field
                            .resolve_to_declaration(db)
                            .ok_or_else(|| malformed("Could not resolve RsStructLiteralField"))?;
                        let index = declarations
                            .iter()
                            .position(|it| it.node_key() == declaration.node_key())
                            .ok_or_else(|| {
                                malformed("Can't find RsFieldDecl for RsStructLiteralField")
                            })?;
                        let (ty, assignee) = match field.syntax_node(db).expr().map(PsiNode::new) {
                            Some(expr) => {
                                let ty = expr.type_(db);
                                let assignee = self.mirror_assignee(&expr, &ty)?;
                                (ty, assignee)
                            }
                            None => {
                                let place = self.mirror_rs_struct_literal_field(&field)?;
                                (place.ty.clone(), ThirAssignee::Place(Box::new(place)))
                            }
                        };
                        Ok(ThirAssigneePart {
                            projection: ThirAssigneeProjection::Field(index),
                            ty,
                            assignee,
                        })
                    })
                    .collect::<Result<_, ThirError>>()?;
                Ok(ThirAssignee::Destructure(parts))
            }
            RsExpr::ArrayExpr(array) => {
                let TyKind::Array(array_ty) = ty.kind() else {
                    return Err(unsupported("destructuring assignment of a non-array"));
                };
                let elements = PsiNode::new(array)
                    .array_elements(db)
                    .ok_or_else(|| malformed("Array repeat expression as an assignee"))?;
                let rest = elements.iter().position(|it| is_rest_expr(db, it));
                let min_length = elements.len() - usize::from(rest.is_some());
                let element_ty = array_ty.base.clone();
                let parts = elements
                    .iter()
                    .enumerate()
                    .filter(|&(position, _)| Some(position) != rest)
                    .map(|(position, element)| {
                        let projection = match rest {
                            Some(rest) if position > rest => {
                                ThirAssigneeProjection::ConstantIndex {
                                    offset: (elements.len() - position) as i64,
                                    min_length: min_length as i64,
                                    from_end: true,
                                }
                            }
                            _ => ThirAssigneeProjection::ConstantIndex {
                                offset: position as i64,
                                min_length: min_length as i64,
                                from_end: false,
                            },
                        };
                        let assignee = self.mirror_assignee(element, &element_ty)?;
                        Ok(ThirAssigneePart {
                            projection,
                            ty: element_ty.clone(),
                            assignee,
                        })
                    })
                    .collect::<Result<_, ThirError>>()?;
                Ok(ThirAssignee::Destructure(parts))
            }
            _ => Ok(ThirAssignee::Place(Box::new(
                self.mirror_expr(expr, expr.as_span())?,
            ))),
        }
    }

    fn mirror_exprs(&mut self, exprs: &[PsiNode<RsExpr>]) -> Result<Vec<ThirExpr>, ThirError> {
        exprs
            .iter()
            .map(|expr| self.mirror_expr(expr, expr.as_span()))
            .collect()
    }

    /// Mirrors an operand the syntax requires but that may be missing in incomplete code.
    fn mirror_operand(
        &mut self,
        operand: Option<&PsiNode<RsExpr>>,
        message: &str,
    ) -> Result<ThirExpr, ThirError> {
        let operand = operand.ok_or_else(|| malformed(message))?;
        self.mirror_expr(operand, operand.as_span())
    }

    fn mirror_binary_operands(
        &mut self,
        left: Option<PsiNode<RsExpr>>,
        right: Option<PsiNode<RsExpr>>,
        message: &str,
    ) -> Result<(Box<ThirExpr>, Box<ThirExpr>), ThirError> {
        let left = self.mirror_operand(left.as_ref(), "Could not get lhs of binary operator")?;
        let right = self.mirror_operand(right.as_ref(), message)?;
        Ok((Box::new(left), Box::new(right)))
    }

    /// The callee and the arguments (the receiver first) of a method call, mirrored with the
    /// adjustments of the receiver spanning the whole call.
    fn mirror_method_call(
        &mut self,
        method_call: &PsiNode<RsMethodCall>,
        receiver: &PsiNode<RsExpr>,
        temp_lifetime: Option<Scope>,
    ) -> Result<(ThirExpr, Vec<ThirExpr>), ThirError> {
        let db = self.db;
        let callee = self.method_callee(method_call, method_call.as_span(), temp_lifetime)?;
        let arguments = value_arguments(
            method_call.syntax_node(db).value_argument_list(),
            "Could not get arguments of method call",
        )?;
        let args = self.mirror_exprs(&[vec![receiver.clone()], arguments].concat())?;
        Ok((callee, args))
    }
}

/// How the overloaded call of a callee of type `callee_ty`, which is not a function type,
/// borrows it: `Fn::call` and `AsyncFn::async_call` take `&self`, `FnMut::call_mut` and
/// `AsyncFnMut::async_call_mut` take `&mut self`. `None` if the callee is moved or copied.
fn overloaded_call_borrow_kind(
    db: &RoverDb,
    call: &PsiNode<RsCallExpr>,
    callee_ty: &Ty,
) -> Option<(MirBorrowKind, Mutability)> {
    if matches!(
        callee_ty.kind(),
        TyKind::FunctionDef(_) | TyKind::FunctionPointer(_) | TyKind::Closure(_) | TyKind::Unknown
    ) {
        return None;
    }
    let lookup = ImplLookup::relative_to(db, call);
    let items = lookup.items();
    let implements = |trait_: Option<PsiNode<RsTraitItem>>| {
        trait_.is_some_and(|trait_| {
            let args = TyInfer::ty_var(None);
            let trait_ref = TraitRef::new(callee_ty.clone(), trait_.with_subst(db, &[args]));
            lookup.can_select(&trait_ref, 0)
        })
    };
    if implements(items.fn_(db)) || implements(items.async_fn(db)) {
        Some((MirBorrowKind::Shared, Mutability::Immutable))
    } else if implements(items.fn_mut(db)) || implements(items.async_fn_mut(db)) {
        let kind = MirBorrowKind::Mut {
            allow_two_phase_borrow: false,
        };
        Some((kind, Mutability::Mutable))
    } else {
        None
    }
}

fn malformed(message: &str) -> ThirError {
    ThirError::Malformed(message.to_owned())
}

/// `*Deref::deref(args)` or `*Index::index(args)` (or their `mut` versions): the place of type
/// `place_ty` that an overloaded dereference or indexing denotes, through the reference returned
/// by the operator method of type `fn_ty`.
// https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/thir/cx/expr.rs#L986
fn overloaded_place(
    fn_ty: Ty,
    place_ty: Ty,
    mutability: Mutability,
    args: Vec<ThirExpr>,
    span: MirSpan,
    temp_lifetime: Option<Scope>,
) -> ThirExpr {
    let ref_ty = Ty::from(TyReference::new(place_ty.clone(), mutability));
    let callee = ThirExpr::new(ThirExprKind::ZstLiteral, fn_ty.clone(), span.clone())
        .with_lifetime(temp_lifetime.clone());
    let call = ThirExpr::new(
        ThirExprKind::Call {
            fn_ty,
            callee: Box::new(callee),
            args,
            from_call: false,
        },
        ref_ty,
        span.clone(),
    )
    .with_lifetime(temp_lifetime.clone());
    ThirExpr::new(
        ThirExprKind::Deref {
            arg: Box::new(call),
        },
        place_ty,
        span,
    )
    .with_lifetime(temp_lifetime)
}

fn borrow_kind(mutability: Mutability) -> MirBorrowKind {
    match mutability {
        Mutability::Mutable => MirBorrowKind::Mut {
            allow_two_phase_borrow: false,
        },
        Mutability::Immutable => MirBorrowKind::Shared,
    }
}

fn unsupported(message: impl Into<String>) -> ThirError {
    ThirError::Unsupported(message.into())
}

fn element_of<N: AstNode>(node: &PsiNode<N>) -> AnyRsElement {
    AnyRsElement::from_psi_node(node.upcast())
        .expect("invariant: every Rust PSI element is an AnyRsElement")
}

/// The element a span points into, which is the element of the scope built for it.
fn span_element(span: &MirSpan) -> Result<AnyRsElement, ThirError> {
    span.reference()
        .and_then(|reference| AnyRsElement::from_psi_node(reference.node()?.clone()))
        .ok_or_else(|| malformed("Span without a Rust element"))
}

fn resolve_path_expr(db: &RoverDb, path: &PsiNode<RsPathExpr>) -> Option<AnyRsElement> {
    path.path(db)?.reference(db)?.resolve(db)
}

fn value_arguments(
    list: Option<RsValueArgumentList>,
    message: &str,
) -> Result<Vec<PsiNode<RsExpr>>, ThirError> {
    let list = list.ok_or_else(|| malformed(message))?;
    Ok(list.expr_list().map(PsiNode::new).collect())
}

/// The loop (or labeled block) a `break` or `continue` expression jumps out of.
fn loop_target(db: &RoverDb, expr: &impl RsLabelReferenceOwner) -> Result<AnyRsElement, ThirError> {
    match expr.label(db) {
        Some(label) => label
            .reference(db)
            .and_then(|it| it.resolve(db))
            .and_then(|label_decl| label_decl.parent(db))
            .and_then(AnyRsElement::from_psi_node)
            .ok_or_else(|| malformed("Cannot resolve the target of a labeled jump")),
        None => expr
            .contexts(db)
            .find(|it| AnyRsLooplikeExpr::can_cast(it.raw_kind()))
            .and_then(AnyRsElement::from_psi_node)
            .ok_or_else(|| malformed("Could not find the loop of a jump")),
    }
}

/// Whether `expr` is the rest `..` of a destructuring assignment.
fn is_rest_expr(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    expr.cast::<RsRangeExpr>().is_some_and(|range| {
        let range = range.syntax_node(db);
        range.dotdot().is_some() && range.expr_list().next().is_none()
    })
}

/// The indices of the fields the `elements` of a destructuring tuple or tuple struct with
/// `field_count` fields are assigned from, `None` for the rest `..`.
fn assignee_indices(
    db: &RoverDb,
    elements: &[PsiNode<RsExpr>],
    field_count: usize,
) -> Result<Vec<Option<usize>>, ThirError> {
    let rest = elements.iter().position(|it| is_rest_expr(db, it));
    let explicit = elements.len() - usize::from(rest.is_some());
    if explicit > field_count || (rest.is_none() && explicit != field_count) {
        return Err(malformed(
            "Wrong number of fields in a destructuring assignment",
        ));
    }
    Ok((0..elements.len())
        .map(|position| match rest {
            Some(rest) if position == rest => None,
            Some(rest) if position > rest => Some(field_count - (elements.len() - position)),
            _ => Some(position),
        })
        .collect())
}

fn has_let_expr(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    if let Some(binary) = expr.cast::<RsBinaryExpr>() {
        return binary.left(db).is_some_and(|left| has_let_expr(db, &left))
            || binary
                .right(db)
                .is_some_and(|right| has_let_expr(db, &right));
    }
    expr.cast::<RsLetExpr>().is_some()
}

fn get_definition_and_variant_index(
    db: &RoverDb,
    owner: &AnyRsFieldsOwner,
) -> Result<(AnyRsStructOrEnumItemElement, MirVariantIndex), ThirError> {
    match owner {
        AnyRsFieldsOwner::StructItem(struct_item) => Ok((struct_item.clone().into(), 0)),
        AnyRsFieldsOwner::EnumVariant(variant) => {
            let enum_item = variant.parent_enum(db);
            let variant_index = enum_item
                .index_of_variant(db, variant)
                .ok_or_else(|| malformed("Can't find enum variant"))?;
            Ok((enum_item.into(), variant_index))
        }
    }
}

fn index_of_field_key(db: &RoverDb, owner: &AnyRsFieldsOwner, field: NodeKey) -> Option<usize> {
    owner
        .fields(db)
        .iter()
        .position(|it| it.node_key() == field)
}

fn index_of_field_decl(
    db: &RoverDb,
    owner: &AnyRsFieldsOwner,
    field: &AnyRsFieldDecl,
) -> Option<usize> {
    index_of_field_key(db, owner, field.node_key())
}

pub trait MirrorRsEnumItemExt {
    fn index_of_variant(
        &self,
        db: &RoverDb,
        variant: &PsiNode<RsEnumVariant>,
    ) -> Option<MirVariantIndex>;

    fn discriminants(&self, db: &RoverDb) -> Vec<(MirVariantIndex, MirDiscriminant)>;
}

impl MirrorRsEnumItemExt for PsiNode<RsEnumItem> {
    fn index_of_variant(
        &self,
        db: &RoverDb,
        variant: &PsiNode<RsEnumVariant>,
    ) -> Option<MirVariantIndex> {
        self.variants(db).iter().position(|it| it == variant)
    }

    fn discriminants(&self, db: &RoverDb) -> Vec<(MirVariantIndex, MirDiscriminant)> {
        (0..self.variants(db).len())
            .map(|index| (index, index as MirDiscriminant))
            .collect()
    }
}

pub trait MirrorRsStructOrEnumItemElementExt {
    fn variant(&self, db: &RoverDb, index: MirVariantIndex) -> AnyRsFieldsOwner;
}

impl MirrorRsStructOrEnumItemElementExt for AnyRsStructOrEnumItemElement {
    fn variant(&self, db: &RoverDb, index: MirVariantIndex) -> AnyRsFieldsOwner {
        match self {
            AnyRsStructOrEnumItemElement::StructItem(struct_item) => struct_item.clone().into(),
            AnyRsStructOrEnumItemElement::EnumItem(enum_item) => {
                enum_item.variants(db).swap_remove(index).into()
            }
        }
    }
}

pub trait MirrorRsFieldsOwnerExt {
    fn index_of_field<F: RsFieldDecl>(&self, db: &RoverDb, field: &PsiNode<F>) -> Option<usize>;
}

impl<N: RsFieldsOwner> MirrorRsFieldsOwnerExt for PsiNode<N> {
    fn index_of_field<F: RsFieldDecl>(&self, db: &RoverDb, field: &PsiNode<F>) -> Option<usize> {
        AnyRsFieldsOwner::from_psi_node(self.upcast())?.index_of_field(db, field)
    }
}

impl MirrorRsFieldsOwnerExt for AnyRsFieldsOwner {
    fn index_of_field<F: RsFieldDecl>(&self, db: &RoverDb, field: &PsiNode<F>) -> Option<usize> {
        index_of_field_key(db, self, field.node_key())
    }
}
