//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/infer/TypeInferenceWalker.kt

use std::any::Any;

use rover_base::cancel::check_canceled_current;
use rover_cargo::project::workspace::PackageOrigin;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsArrayExpr, RsBinaryExpr, RsBlock, RsBlockExpr, RsBreakExpr, RsCallExpr, RsCastExpr,
    RsConstParameter, RsConstant, RsDotExpr, RsEnumVariant, RsExpr, RsExprStmt, RsFieldLookup,
    RsForExpr, RsFunction, RsIfExpr, RsImplItem, RsIndexExpr, RsLambdaExpr, RsLetDecl, RsLetExpr,
    RsLitExpr, RsLoopExpr, RsMacroCall, RsMacroExpr, RsMatchExpr, RsMethodCall, RsParenExpr, RsPat,
    RsPatBinding, RsPatField, RsPatIdent, RsPath, RsPathExpr, RsPathType, RsPostfixDecExpr,
    RsPostfixIncExpr, RsPrefixIncExpr, RsRangeExpr, RsReplCodeFragmentElement, RsRetExpr,
    RsSelfParameter, RsStmt, RsStructItem, RsStructLiteral, RsStructLiteralField, RsTraitItem,
    RsTryExpr, RsTupleExpr, RsTupleFields, RsTypeAlias, RsTypeReference, RsUnaryExpr, RsWhileExpr,
    RsYieldExpr,
};
use rover_syntax::ptr::NodeKey;
use rustc_hash::FxHashMap;

use crate::macros::{MacroExpansion, MacroExpansionKind};
use crate::psi::element::{
    AnyRsElement, AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode,
};
use crate::psi::ext::*;
use crate::resolve::impl_lookup::TraitImplSource;
use crate::resolve::ref_::{
    MethodResolveVariant, RsPathReferenceImplExt,
    resolve_field_lookup_reference_with_receiver_type,
    resolve_method_call_reference_with_receiver_type,
};
use crate::resolve::scope_entry::ScopeEntry;
use crate::resolve::{
    AnyScopeEntry, AssocItemScopeEntry, ImplLookup, KnownItems, KnownItemsRsElementExt,
    collect_resolve_variants_as_scope_entries, process_path_resolve_variants,
};
use crate::stubs::stub_implementations::RsStubLiteralKind;
use crate::types::bound_element::BoundElement;
use crate::types::consts::const_::{
    AssignmentOp, BinaryOperator, BoolOp, Const, ConstExpr, ConstExprValue, ConstKind,
    CtConstParameter, CtInferVar, UnaryOperator,
};
use crate::types::extensions::{
    ExtensionsRsNamedElementExt, ExtensionsRsTraitOrImplExt, ExtensionsRsTypeReferenceExt,
};
use crate::types::infer::autoderef::{Autoderef, AutoderefExt, AutoderefKind};
use crate::types::infer::expectation::Expectation;
use crate::types::infer::fold::FoldExt;
use crate::types::infer::fulfillment::{Obligation, Predicate};
use crate::types::infer::pattern_matching::PatternMatchingExt;
use crate::types::infer::ty_lowering::{TyLowering, TyLoweringExt};
use crate::types::infer::type_inference::{
    Adjustment, AutorefOrPtrAdjustment, MethodPick, ResolvedPath, RsInferenceContext,
    RsInferenceData, TyWithObligations, TypeError, TypeInferenceMarks,
    TypeInferenceRsGenericDeclarationExt,
};
use crate::types::regions::region::Region;
use crate::types::substitution::{FxIndexMap, Substitution, TypeSubstExt};
use crate::types::trait_ref::TraitRef;
use crate::types::ty::{
    AnyRsStructOrEnumItemElement, BorrowKind, FnSig, Mutability, RsCallable, Ty, TyAnon, TyArray,
    TyClosure, TyFloat, TyFunctionDef, TyFunctionPointer, TyInfer, TyInteger, TyKind, TyPointer,
    TyProjection, TyReference, TySlice, TyTraitObject, TyTuple, TyTypeParameter, TypeFoldable,
    TypeFolder, Unsafety,
};
use crate::utils::evaluation::{
    ConstExprEvaluatorRsElementExt, ConstExprEvaluatorRsExprExt, PathExprResolver,
};
use crate::utils::rs_diagnostic::{FixDescriptor, RsDiagnostic, RsDiagnosticKind};

mod call;
mod control_flow;
mod expr;
mod macros;
mod path;

pub use self::call::TypeInferenceWalkerRsSelfParameterExt;
pub use self::expr::is_builtin_index;

pub struct RsTypeInferenceWalker<'a, 'db> {
    pub ctx: &'a RsInferenceContext<'db>,
    pub lookup: &'a ImplLookup<'db>,
    return_ty: Ty,
    try_ty: Option<Ty>,
    yield_ty: Option<Ty>,
}

impl<'a, 'db> RsTypeInferenceWalker<'a, 'db> {
    pub fn new(
        ctx: &'a RsInferenceContext<'db>,
        lookup: &'a ImplLookup<'db>,
        return_ty: Ty,
    ) -> RsTypeInferenceWalker<'a, 'db> {
        RsTypeInferenceWalker {
            ctx,
            lookup,
            try_ty: Some(return_ty.clone()),
            return_ty,
            yield_ty: None,
        }
    }

    fn db(&self) -> &'db RoverDb {
        self.ctx.db
    }

    fn items(&self) -> &'a KnownItems {
        &self.ctx.items
    }

    fn struct_literal_field_type(&self, field: &PsiNode<RsStructLiteralField>) -> Ty {
        let db = self.db();
        field
            .resolve_to_declaration(db)
            .and_then(|it| it.type_reference(db))
            .map(|it| it.raw_type(db))
            .unwrap_or_else(Ty::unknown)
    }

    fn resolve_type_vars_with_obligations(&self, ty: &Ty) -> Ty {
        self.ctx.resolve_type_vars_with_obligations(self.lookup, ty)
    }

    fn select_obligations_where_possible(&self) {
        self.ctx
            .fulfill
            .select_where_possible(self.ctx, self.lookup);
    }

    fn infer_block_expr_type(
        &mut self,
        block_expr: &PsiNode<RsBlockExpr>,
        expected: Expectation,
    ) -> Ty {
        let db = self.db();
        if block_expr.is_try(db) {
            return self.infer_try_block_expr_type(block_expr, expected);
        }
        if block_expr.is_async(db) {
            return self.infer_async_block_expr_type(block_expr, expected);
        }
        let ty = match block_expr.block(db) {
            Some(block) => self.infer_block_type(&block, expected, false),
            None => Ty::unknown(),
        };
        self.infer_labeled_expr_type(&AnyRsLabeledExpression::from(block_expr.clone()), ty, true)
    }

    fn infer_try_block_expr_type(
        &mut self,
        block_expr: &PsiNode<RsBlockExpr>,
        expected: Expectation,
    ) -> Ty {
        let db = self.db();
        let result_ty = expected
            .only_has_ty(self.ctx)
            .unwrap_or_else(|| TyInfer::ty_var(None));
        let old_try_ty = self.try_ty.replace(result_ty.clone());
        let ok_ty = match block_expr.block(db) {
            Some(block) => self.infer_block_type(&block, Expectation::NoExpectation, false),
            None => Ty::unknown(),
        };
        self.register_try_projection(result_ty.clone(), ok_ty);
        self.try_ty = old_try_ty;
        result_ty
    }

    fn infer_async_block_expr_type(
        &mut self,
        block_expr: &PsiNode<RsBlockExpr>,
        expected: Expectation,
    ) -> Ty {
        let db = self.db();
        let resolved_expected_type = expected
            .ty_as_nullable(self.ctx)
            .map(|it| self.resolve_type_vars_with_obligations(&it))
            .filter(|it| !matches!(it.kind(), TyKind::Infer(TyInfer::TyVar(_))));
        let ret_ty = match resolved_expected_type {
            Some(ty) => self.register(self.lookup.lookup_future_output_ty(&ty, false)),
            None => TyInfer::ty_var(None),
        };
        if let Some(block) = block_expr.block(db) {
            let mut walker = RsTypeInferenceWalker::new(self.ctx, self.lookup, ret_ty.clone());
            walker.infer_block_type(&block, Expectation::ExpectHasType(ret_ty.clone()), true);
        }
        self.items()
            .make_future(db, self.resolve_type_vars_with_obligations(&ret_ty))
    }

    pub fn infer_fn_body(&mut self, block: &PsiNode<RsBlock>) -> Ty {
        let return_ty = self.return_ty.clone();
        self.infer_block_type_coercable_to(block, return_ty)
    }

    pub fn infer_lambda_body(&mut self, expr: &PsiNode<RsExpr>) -> Ty {
        let return_ty = self.return_ty.clone();
        self.infer_type_coercable_to(expr, return_ty)
    }

    fn infer_block_type_coercable_to(&mut self, block: &PsiNode<RsBlock>, expected: Ty) -> Ty {
        self.infer_block_type(block, Expectation::ExpectHasType(expected), true)
    }

    fn infer_block_type(
        &mut self,
        block: &PsiNode<RsBlock>,
        expected: Expectation,
        coerce: bool,
    ) -> Ty {
        let db = self.db();
        let expanded = block.expanded_stmts_and_tail_expr(db);
        let (stmts, tail_expr) = &*expanded;
        let mut is_diverging = false;
        for stmt in stmts {
            let result = self.process_statement(stmt);
            is_diverging = result || is_diverging;
        }
        let ty = match (tail_expr, expected) {
            (Some(tail_expr), Expectation::ExpectHasType(expected)) if coerce => {
                self.infer_type_coercable_to(tail_expr, expected)
            }
            (Some(tail_expr), expected) => self.infer_expr_type(tail_expr, expected, Needs::None),
            (None, _) => Ty::unit(),
        };
        if is_diverging { Ty::never() } else { ty }
    }

    pub fn infer_repl_code_fragment(&mut self, element: &PsiNode<RsReplCodeFragmentElement>) {
        for stmt in element.children_of_type::<PsiNode<RsStmt>>(self.db()) {
            self.process_statement(&stmt);
        }
    }

    /// Returns `true` if the statement is always diverging.
    fn process_statement(&mut self, psi: &PsiNode<RsStmt>) -> bool {
        let db = self.db();
        if let Some(let_decl) = psi.cast::<RsLetDecl>() {
            let explicit_ty = let_decl
                .type_reference(db)
                .map(|it| self.normalize_associated_types_in(&it.raw_type(db)));
            let syntax = let_decl.syntax_node(db);
            let pat = syntax.pat().map(PsiNode::new);
            // The type before coercion tells whether the initializer is always diverging, so
            // `infer_type_coercable_to` can't be used here.
            let (inferred_ty, coerced_inferred_ty) = match let_decl.expr(db) {
                Some(expr) => {
                    let pat_has_ref_mut = pat
                        .as_ref()
                        .is_some_and(|pat| pat_has_ref_mut_binding(db, pat));
                    let initializer_needs = if pat_has_ref_mut {
                        Needs::MutPlace
                    } else {
                        Needs::None
                    };
                    let inferred_ty = self.infer_expr_type(
                        &expr,
                        Expectation::maybe_has_type(explicit_ty.clone()),
                        initializer_needs,
                    );
                    let coerced_ty = match &explicit_ty {
                        Some(explicit_ty)
                            if self.coerce(
                                &any_element(&expr),
                                inferred_ty.clone(),
                                explicit_ty.clone(),
                            ) =>
                        {
                            explicit_ty.clone()
                        }
                        _ => inferred_ty.clone(),
                    };
                    (inferred_ty, coerced_ty)
                }
                None => (Ty::unknown(), TyInfer::ty_var(None)),
            };
            if let Some(pat) = &pat {
                let ty = explicit_ty.unwrap_or_else(|| {
                    self.resolve_type_vars_with_obligations(&coerced_inferred_ty)
                });
                self.extract_pat_bindings(pat, ty);
            }
            if let Some(block) = syntax.let_else_branch().and_then(|it| it.block()) {
                self.infer_block_type(
                    &PsiNode::new(block),
                    Expectation::ExpectHasType(Ty::never()),
                    true,
                );
            }
            return inferred_ty.is_never();
        }
        if let Some(expr_stmt) = psi.cast::<RsExprStmt>() {
            return expr_stmt
                .expr(db)
                .is_some_and(|expr| self.infer_type(&expr).is_never());
        }
        false
    }

    fn infer_expr_type_expected_ty(&mut self, expr: &PsiNode<RsExpr>, expected: Option<Ty>) -> Ty {
        self.infer_expr_type(expr, Expectation::maybe_has_type(expected), Needs::None)
    }

    fn infer_expr_type(
        &mut self,
        expr: &PsiNode<RsExpr>,
        expected: Expectation,
        needs: Needs,
    ) -> Ty {
        check_canceled_current();
        let db = self.db();
        if self.ctx.is_type_inferred(expr) {
            tracing::error!("Trying to infer expression type twice: {expr:?}");
            return self.ctx.get_expr_type(expr);
        }

        if matches!(
            expr.kind(),
            SyntaxKind::PATH_EXPR | SyntaxKind::DOT_EXPR | SyntaxKind::CALL_EXPR
        ) && let Some(ty) = expected.ty_as_nullable(self.ctx)
        {
            self.ctx.write_expected_expr_ty(expr, ty);
        }

        let ty = match expr.kind() {
            SyntaxKind::PATH_EXPR => self.infer_path_expr_type(&downcast(expr)),
            SyntaxKind::STRUCT_LITERAL => self.infer_struct_literal_type(&downcast(expr), expected),
            SyntaxKind::TUPLE_EXPR => self.infer_tuple_expr_type(&downcast(expr), expected),
            SyntaxKind::PAREN_EXPR => match downcast::<RsParenExpr>(expr).expr(db) {
                Some(inner) => self.infer_expr_type(&inner, expected, Needs::None),
                None => Ty::unknown(),
            },
            SyntaxKind::UNIT_EXPR => Ty::unit(),
            SyntaxKind::CAST_EXPR => self.infer_cast_expr_type(&downcast(expr)),
            SyntaxKind::CALL_EXPR => self.infer_call_expr_type(&downcast(expr), expected),
            SyntaxKind::DOT_EXPR => self.infer_dot_expr_type(&downcast(expr), expected),
            SyntaxKind::LIT_EXPR => self.infer_lit_expr_type(&downcast(expr), expected),
            SyntaxKind::BLOCK_EXPR => self.infer_block_expr_type(&downcast(expr), expected),
            SyntaxKind::IF_EXPR => self.infer_if_expr_type(&downcast(expr), expected),
            SyntaxKind::LOOP_EXPR => self.infer_loop_expr_type(&downcast(expr)),
            SyntaxKind::WHILE_EXPR => self.infer_while_expr_type(&downcast(expr)),
            SyntaxKind::FOR_EXPR => self.infer_for_expr_type(&downcast(expr)),
            SyntaxKind::MATCH_EXPR => self.infer_match_expr_type(&downcast(expr), expected),
            SyntaxKind::UNARY_EXPR => self.infer_unary_expr_type(&downcast(expr), expected),
            SyntaxKind::BINARY_EXPR => self.infer_binary_expr_type(&downcast(expr)),
            SyntaxKind::TRY_EXPR => self.infer_try_expr_type(&downcast(expr)),
            SyntaxKind::ARRAY_EXPR => self.infer_array_type(&downcast(expr), expected),
            SyntaxKind::RANGE_EXPR => self.infer_range_type(&downcast(expr)),
            SyntaxKind::INDEX_EXPR => self.infer_index_expr_type(&downcast(expr)),
            SyntaxKind::MACRO_EXPR => self.infer_macro_expr_type(&downcast(expr), expected),
            SyntaxKind::LAMBDA_EXPR => self.infer_lambda_expr_type(&downcast(expr), expected),
            SyntaxKind::YIELD_EXPR => self.infer_yield_expr_type(&downcast(expr)),
            SyntaxKind::RET_EXPR => self.infer_ret_expr_type(&downcast(expr)),
            SyntaxKind::BREAK_EXPR => self.infer_break_expr_type(&downcast(expr)),
            SyntaxKind::LET_EXPR => self.infer_let_expr_type(&downcast(expr)),
            SyntaxKind::PREFIX_INC_EXPR => {
                self.infer_prefix_inc_expr_type(&downcast(expr), expected)
            }
            SyntaxKind::POSTFIX_INC_EXPR => {
                self.infer_postfix_inc_expr_type(&downcast(expr), expected)
            }
            SyntaxKind::POSTFIX_DEC_EXPR => {
                self.infer_postfix_dec_expr_type(&downcast(expr), expected)
            }
            SyntaxKind::CONT_EXPR => Ty::never(),
            _ => Ty::unknown(),
        };

        self.ctx.write_expr_ty(expr, ty.clone());

        if needs == Needs::MutPlace {
            self.ctx
                .convert_place_derefs_to_mutable(&unwrap_paren_exprs(db, expr));
        }

        ty
    }

    pub fn infer_type_coercable_to(&mut self, expr: &PsiNode<RsExpr>, expected: Ty) -> Ty {
        let inferred = self.infer_expr_type(
            expr,
            Expectation::maybe_has_type(Some(expected.clone())),
            Needs::None,
        );
        if self.coerce(&any_element(expr), inferred.clone(), expected.clone()) {
            expected
        } else {
            inferred
        }
    }

    pub fn infer_type(&mut self, expr: &PsiNode<RsExpr>) -> Ty {
        self.infer_expr_type(expr, Expectation::NoExpectation, Needs::None)
    }

    pub fn coerce(&mut self, element: &AnyRsElement, inferred: Ty, expected: Ty) -> bool {
        let inferred = self.resolve_type_vars_with_obligations(&inferred);
        let expected = self.resolve_type_vars_with_obligations(&expected);
        self.coerce_resolved(element, inferred, expected)
    }

    fn coerce_resolved(&mut self, element: &AnyRsElement, inferred: Ty, expected: Ty) -> bool {
        if let Some(expr) = element.cast::<PsiNode<RsExpr>>() {
            self.ctx.write_expected_expr_ty_coercable(&expr);
        }
        match self.ctx.try_coerce(self.lookup, &inferred, &expected) {
            Ok(ok) => {
                self.ctx.apply_adjustments(element, ok.adjustments);
                self.ctx
                    .fulfill
                    .register_predicate_obligations(self.ctx, ok.obligations);
                true
            }
            Err(err @ TypeError::TypeMismatch { .. }) => {
                self.check_type_mismatch(&err, element, inferred, expected);
                false
            }
            Err(TypeError::ConstMismatch { const1, const2 }) => {
                if !Self::is_ignored_const(&const1) && !Self::is_ignored_const(&const2) {
                    self.report_type_mismatch(element, expected, inferred);
                }
                false
            }
        }
    }

    fn check_type_mismatch(
        &mut self,
        result: &TypeError,
        element: &AnyRsElement,
        inferred: Ty,
        expected: Ty,
    ) {
        let TypeError::TypeMismatch { ty1, ty2 } = result else {
            return;
        };
        let is_trait_object_mismatch = self.is_trait_object_mismatch(ty1, ty2);
        if !is_trait_object_mismatch && (Self::is_ignored_ty(ty1) || Self::is_ignored_ty(ty2)) {
            return;
        }
        if let (TyKind::Reference(expected_ref), TyKind::Reference(inferred_ref)) =
            (expected.kind(), inferred.kind())
            && !is_trait_object_mismatch
            && (expected.contains_ty_of_class(Self::is_ignored_ty)
                || inferred.contains_ty_of_class(Self::is_ignored_ty))
        {
            // Mismatches with unknown types are still reported when `&mut` is needed but
            // `&` is present.
            if !(expected_ref.mutability == Mutability::Mutable
                && inferred_ref.mutability == Mutability::Immutable)
            {
                return;
            }
        }
        self.report_type_mismatch(element, expected, inferred);
    }

    /// Whether `ty1` and `ty2` are trait objects (possibly behind references or raw pointers)
    /// that are certainly distinct: their principal
    /// traits differ, or they have the same principal trait with fully known but different
    /// generic arguments or associated types.
    fn is_trait_object_mismatch(&self, ty1: &Ty, ty2: &Ty) -> bool {
        let (object1, object2) = match (ty1.kind(), ty2.kind()) {
            (TyKind::TraitObject(object1), TyKind::TraitObject(object2)) => (object1, object2),
            (TyKind::Reference(ref1), TyKind::Reference(ref2)) => {
                return self.is_trait_object_mismatch(&ref1.referenced, &ref2.referenced);
            }
            (TyKind::Pointer(ptr1), TyKind::Pointer(ptr2)) => {
                return self.is_trait_object_mismatch(&ptr1.referenced, &ptr2.referenced);
            }
            _ => return false,
        };
        if object1.has_unresolved_bound || object2.has_unresolved_bound {
            return false;
        }
        let db = self.db();
        let principal = |object: &TyTraitObject| {
            let mut non_auto = object.traits.iter().filter(|it| !it.element.is_auto(db));
            match (non_auto.next(), non_auto.next()) {
                (Some(principal), None) => Some(principal.clone()),
                _ => None,
            }
        };
        let (Some(principal1), Some(principal2)) = (principal(object1), principal(object2)) else {
            return false;
        };
        if principal1.element != principal2.element {
            return true;
        }
        !principal1.contains_ty_of_class(Self::is_ignored_ty)
            && !principal2.contains_ty_of_class(Self::is_ignored_ty)
            && !self
                .ctx
                .probe(|| self.ctx.combine_bound_elements(&principal1, &principal2))
    }

    /// Another awful hack: check that inner expressions did not annotated as an error to
    /// disallow annotation intersections. This should be done in a different way.
    fn report_type_mismatch(&mut self, element: &AnyRsElement, expected: Ty, inferred: Ty) {
        let db = self.db();
        let intersects = self
            .ctx
            .diagnostics
            .borrow()
            .iter()
            .any(|it| is_ancestor_of_key(db, element, it.element));
        if !intersects {
            self.ctx.report_type_mismatch(element, expected, inferred);
        }
    }

    // TODO should be replaced with coerceMany
    fn get_more_complete_type(&self, types: &[Ty]) -> Ty {
        let mut types = types.iter().cloned();
        match types.next() {
            Some(first) => types.fold(first, |acc, ty| self.get_more_complete_type_pair(acc, ty)),
            None => Ty::unknown(),
        }
    }

    // TODO should be replaced with coerceMany
    fn get_more_complete_type_pair(&self, ty1: Ty, ty2: Ty) -> Ty {
        if ty1.is_never() {
            ty2
        } else if ty2.is_never() {
            ty1
        } else if ty1.is_unknown() {
            ty2
        } else {
            let _ = self.ctx.combine_types(&ty1, &ty2);
            ty1
        }
    }

    fn register_try_projection(&self, result_ty: Ty, assoc_type_ty: Ty) {
        let db = self.db();
        let Some(try_trait) = self.items().try_(db) else {
            return;
        };
        let Some(assoc_type) = find_try_output_type(db, &try_trait) else {
            return;
        };
        let projection =
            TyProjection::value_of_with_type(db, result_ty, BoundElement::new(assoc_type));
        let obligation = Obligation::from_predicate(Predicate::Projection {
            projection_ty: projection,
            ty: assoc_type_ty,
        });
        self.ctx
            .fulfill
            .register_predicate_obligation(self.ctx, obligation);
    }

    fn register<T>(&self, ty: TyWithObligations<T>) -> T {
        self.ctx.fulfill.register(self.ctx, ty)
    }

    pub fn extract_parameter_bindings(&mut self, fn_: &PsiNode<RsFunction>) {
        let db = self.db();
        for param in RsFunctionExt::value_parameters(fn_, db) {
            let Some(pat) = param.syntax_node(db).pat() else {
                continue;
            };
            let ty = param
                .type_reference(db)
                .map(|it| self.normalize_associated_types_in(&it.raw_type(db)))
                .unwrap_or_else(Ty::unknown);
            self.extract_pat_bindings(&PsiNode::new(pat), ty);
        }
    }

    fn extract_pat_bindings(&mut self, pat: &PsiNode<RsPat>, ty: Ty) {
        pat.extract_bindings(
            self,
            ty,
            RsBindingModeKind::BindByValue(Mutability::Immutable),
        );
    }

    pub fn write_pat_ty(&self, psi: &PsiNode<RsPat>, ty: Ty) {
        self.ctx.write_pat_ty(psi, ty);
    }

    pub fn write_pat_field_ty(&self, psi: &PsiNode<RsPatField>, ty: Ty) {
        self.ctx.write_pat_field_ty(psi, ty);
    }

    pub fn get_resolved_path(&self, expr: &PsiNode<RsPathExpr>) -> Vec<ResolvedPath> {
        self.ctx.get_resolved_path(expr)
    }

    /// Types whose mismatches are not reported (ignoring possible false-positives, it's only
    /// basic experimental type checking): unknown types, type variables, type parameters,
    /// projections, trait objects and `impl Trait` types.
    pub fn is_ignored_ty(ty: &Ty) -> bool {
        matches!(
            ty.kind(),
            TyKind::Unknown
                | TyKind::Infer(TyInfer::TyVar(_))
                | TyKind::TypeParameter(_)
                | TyKind::Projection(_)
                | TyKind::TraitObject(_)
                | TyKind::Anon(_)
        )
    }

    /// Constants whose mismatches are not reported: unknown constants and inference variables.
    pub fn is_ignored_const(const_: &Const) -> bool {
        matches!(const_.kind(), ConstKind::Unknown | ConstKind::InferVar(_))
    }
}

/// Specifies whether an expression needs mutable a mutable place or not. For example, `*x`
/// expr in `*x = 1;` needs a mutable place but in `a = *x;` is not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Needs {
    MutPlace,
    None,
}

impl Needs {
    fn maybe_mut_place(mutability: Mutability) -> Needs {
        match mutability {
            Mutability::Mutable => Needs::MutPlace,
            Mutability::Immutable => Needs::None,
        }
    }
}

pub trait TypeInferenceWalkerRsFunctionExt {
    /// The `Self` type of the impl or trait the function belongs to.
    fn self_type(&self, db: &RoverDb) -> Option<Ty>;

    fn type_(&self, db: &RoverDb) -> TyFunctionDef;
}

impl TypeInferenceWalkerRsFunctionExt for PsiNode<RsFunction> {
    fn self_type(&self, db: &RoverDb) -> Option<Ty> {
        match self.owner(db) {
            RsAbstractableOwner::Impl { impl_, .. } => Some(impl_.self_type(db)),
            RsAbstractableOwner::Trait(trait_) => Some(trait_.self_type(db)),
            RsAbstractableOwner::Free | RsAbstractableOwner::Foreign => None,
        }
    }

    fn type_(&self, db: &RoverDb) -> TyFunctionDef {
        let callable = RsCallable::Function(self.clone());
        let fn_sig = FnSig::of(db, &callable);
        TyFunctionDef::new(callable, fn_sig)
    }
}

fn infinite_with_ty_unknown(tys: impl Iterator<Item = Ty>) -> impl Iterator<Item = Ty> {
    tys.chain(std::iter::repeat_with(Ty::unknown))
}

pub trait TypeInferenceWalkerKnownItemsExt {
    /// `impl Future<Output = output_ty>`.
    fn make_future(&self, db: &RoverDb, output_ty: Ty) -> Ty;
}

impl TypeInferenceWalkerKnownItemsExt for KnownItems {
    fn make_future(&self, db: &RoverDb, output_ty: Ty) -> Ty {
        let Some(future_trait) = self.future(db) else {
            return Ty::unknown();
        };
        let bound_future = future_trait.subst_assoc_type(db, "Output", Some(output_ty));
        let traits = std::iter::once(bound_future)
            .chain(self.sized(db).map(|it| it.with_subst(db, &[])))
            .collect();
        Ty::from(TyAnon::new(db, None, traits))
    }
}

fn find_vec_for_element_ty(db: &RoverDb, items: &KnownItems, element_ty: Ty) -> Ty {
    make_ty(db, items.vec(db), "T", element_ty)
}

fn find_option_for_element_ty(db: &RoverDb, items: &KnownItems, element_ty: Ty) -> Ty {
    make_ty(db, items.option(db), "T", element_ty)
}

fn find_range_ty(db: &RoverDb, items: &KnownItems, range_name: &str, index_type: Option<Ty>) -> Ty {
    let ty = items
        .find_item::<AnyRsNamedElement>(db, &format!("core::ops::{range_name}"), true)
        .as_ty(db);

    let Some(index_type) = index_type else {
        return ty;
    };

    let Some(type_parameter) = ty.get_type_parameter(db, "Idx") else {
        return ty;
    };
    ty.substitute(&FxIndexMap::from_iter([(type_parameter, index_type)]).to_type_subst())
}

fn make_box(db: &RoverDb, items: &KnownItems, inner_ty: Ty) -> Ty {
    make_ty(db, items.box_(db), "T", inner_ty)
}

/// The declared type of `item` with the type parameter `type_param_name` replaced by
/// `inner_ty` and other type parameters replaced by their defaults.
fn make_ty(
    db: &RoverDb,
    item: Option<AnyRsStructOrEnumItemElement>,
    type_param_name: &str,
    inner_ty: Ty,
) -> Ty {
    let Some(item) = item else {
        return Ty::unknown();
    };
    let item_ty = declared_type_of(db, Some(item.clone()));

    let Some(type_parameter) = item_ty.get_type_parameter(db, type_param_name) else {
        return item_ty;
    };
    let mut substitution_map = FxIndexMap::from_iter([(type_parameter, inner_ty)]);

    let type_parameters = AnyRsGenericDeclaration::from_psi_node(item.psi())
        .map(|it| it.type_parameters(db))
        .unwrap_or_default();
    if type_parameters.len() > 1 {
        // Potentially, it's O(n^2) if item contains O(n) type parameters with default value.
        // But all known stdlib items contain at most one type parameter with default value
        // so it doesn't matter
        for param in type_parameters {
            let Some(name) = param.name(db) else {
                continue;
            };
            let Some(type_reference) = param.type_reference(db) else {
                continue;
            };
            if name.as_str() != type_param_name {
                let Some(type_param) = item_ty.get_type_parameter(db, &name) else {
                    continue;
                };
                substitution_map.insert(type_param, type_reference.raw_type(db));
            }
        }
    }

    item_ty.substitute(&substitution_map.to_type_subst())
}

fn make_generator(db: &RoverDb, items: &KnownItems, yield_ty: Ty, return_ty: Ty) -> Ty {
    let Some(generator_trait) = items.generator(db) else {
        return Ty::unknown();
    };
    let bound_generator = generator_trait
        .subst_assoc_type(db, "Yield", Some(yield_ty))
        .subst_assoc_type(db, "Return", Some(return_ty));
    let traits = std::iter::once(bound_generator)
        .chain(items.sized(db).map(|it| it.with_subst(db, &[])))
        .collect();
    Ty::from(TyAnon::new(db, None, traits))
}

/// The expression handle as a typed handle of the kind the expression has.
fn downcast<N: AstNode>(expr: &PsiNode<RsExpr>) -> PsiNode<N> {
    expr.cast()
        .expect("invariant: the kind of the expression is checked before the cast")
}

fn as_expr<N: AstNode>(node: &PsiNode<N>) -> PsiNode<RsExpr> {
    node.cast().expect("invariant: the node is an expression")
}

fn any_element<N: AstNode>(node: &PsiNode<N>) -> AnyRsElement {
    AnyRsElement::from_psi_node(node.upcast())
        .expect("invariant: every Rust PSI node is an AnyRsElement")
}

/// The signature of a `TyFunctionDef`, `TyFunctionPointer` or `TyClosure`.
fn fn_sig_of(ty: &Ty) -> Option<&FnSig> {
    match ty.kind() {
        TyKind::FunctionDef(it) => Some(&it.fn_sig),
        TyKind::FunctionPointer(it) => Some(&it.fn_sig),
        TyKind::Closure(it) => Some(&it.fn_sig),
        _ => None,
    }
}

fn raw_type_or_unknown(db: &RoverDb, type_reference: Option<PsiNode<RsTypeReference>>) -> Ty {
    type_reference
        .map(|it| it.raw_type(db))
        .unwrap_or_else(Ty::unknown)
}

/// The type declared by `element` if it is a type declaration, IntelliJ-Rust's `asTy`.
fn declared_type_of(db: &RoverDb, element: Option<impl PsiElement>) -> Ty {
    element
        .and_then(|it| AnyRsTypeDeclarationElement::from_psi_node(it.psi()))
        .map(|it| it.declared_type(db))
        .unwrap_or_else(Ty::unknown)
}

/// `&'static ty`.
fn static_ref(ty: Ty) -> Ty {
    Ty::from(TyReference {
        referenced: ty,
        mutability: Mutability::Immutable,
        region: Region::ReStatic,
        aliased_by: None,
    })
}

fn usize_const(value: usize) -> Const {
    ConstExpr::Value(ConstExprValue::Integer {
        value: i64::try_from(value).unwrap_or(i64::MAX),
        expected_ty: Ty::integer(TyInteger::USize),
    })
    .to_const()
}

/// The `Output` associated type of the `Try` trait (`Ok` in older versions of the trait).
fn find_try_output_type(
    db: &RoverDb,
    try_trait: &PsiNode<RsTraitItem>,
) -> Option<PsiNode<RsTypeAlias>> {
    try_trait
        .find_associated_type(db, "Output")
        .or_else(|| try_trait.find_associated_type(db, "Ok"))
}

/// Whether the pattern binds something by `ref mut`.
fn pat_has_ref_mut_binding(db: &RoverDb, pat: &PsiNode<RsPat>) -> bool {
    pat.syntax(db)
        .descendants()
        .filter_map(RsPatIdent::cast)
        .filter_map(|it| it.pat_binding())
        .any(|it| {
            PsiNode::new(it).binding_kind(db)
                == RsBindingModeKind::BindByReference(Mutability::Mutable)
        })
}

/// Whether `element` is the node identified by `key` or one of its ancestors.
fn is_ancestor_of_key(db: &RoverDb, element: &AnyRsElement, key: NodeKey) -> bool {
    let element_key = element.node_key();
    if element_key.tree_id != key.tree_id || !element_key.ptr.range.contains_range(key.ptr.range) {
        return false;
    }
    let Some(root) = element.psi().try_syntax(db).map(|it| it.root()) else {
        return false;
    };
    key.to_node(&root)
        .is_some_and(|node| element.is_ancestor_of(db, &PsiNode::new(RsNode::from(node))))
}

#[cfg(test)]
mod tests {
    use super::call::single_or_filter;
    use super::expr::overloadable_operator;
    use super::path::single_or_none;
    use super::*;
    use crate::types::consts::const_::ArithmeticOp;

    #[test]
    fn single_or_none_requires_exactly_one_item() {
        assert_eq!(single_or_none(std::iter::empty::<i32>()), None);
        assert_eq!(single_or_none([1].into_iter()), Some(1));
        assert_eq!(single_or_none([1, 2].into_iter()), None);
    }

    #[test]
    fn single_or_filter_keeps_single_item() {
        assert_eq!(single_or_filter(vec![1], |_| false), vec![1]);
        assert_eq!(single_or_filter(vec![1, 2, 3], |it| *it != 2), vec![1, 3]);
        assert!(single_or_filter(vec![1, 2], |_| false).is_empty());
    }

    #[test]
    fn overloadable_operators() {
        assert!(overloadable_operator(BinaryOperator::Assignment(AssignmentOp::Eq)).is_none());
        assert!(overloadable_operator(BinaryOperator::Arithmetic(ArithmeticOp::Add)).is_some());
    }

    #[test]
    fn ignored_types() {
        let ignored = [Ty::unknown(), TyInfer::ty_var(None)];
        assert!(ignored.iter().all(RsTypeInferenceWalker::is_ignored_ty));
        assert!(!RsTypeInferenceWalker::is_ignored_ty(&Ty::bool()));
    }
}
