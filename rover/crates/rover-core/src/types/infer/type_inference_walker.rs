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
        ) {
            if let Some(ty) = expected.ty_as_nullable(self.ctx) {
                self.ctx.write_expected_expr_ty(expr, ty);
            }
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
        {
            if expected.contains_ty_of_class(Self::is_ignored_ty)
                || inferred.contains_ty_of_class(Self::is_ignored_ty)
            {
                // Mismatches with unknown types are still reported when `&mut` is needed but
                // `&` is present.
                if !(expected_ref.mutability == Mutability::Mutable
                    && inferred_ref.mutability == Mutability::Immutable)
                {
                    return;
                }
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

    fn infer_lit_expr_type(&mut self, expr: &PsiNode<RsLitExpr>, expected: Expectation) -> Ty {
        let db = self.db();
        match expr.stub_kind(db) {
            Some(RsStubLiteralKind::Boolean(_)) => Ty::bool(),
            Some(RsStubLiteralKind::Char { is_byte, .. }) => {
                if is_byte {
                    Ty::integer(TyInteger::U8)
                } else {
                    Ty::char()
                }
            }
            // TODO infer the actual lifetime
            Some(RsStubLiteralKind::String {
                value,
                is_byte,
                is_c_str,
            }) => {
                if is_byte {
                    let const_ = value
                        .map(|value| usize_const(value.chars().count()))
                        .unwrap_or_else(Const::unknown);
                    static_ref(Ty::from(TyArray::new(Ty::integer(TyInteger::U8), const_)))
                } else if is_c_str {
                    static_ref(declared_type_of(db, expr.known_items(db).c_str(db)))
                } else {
                    static_ref(Ty::str())
                }
            }
            Some(RsStubLiteralKind::Integer { ty, .. }) => {
                if let Some(ty) = ty.and_then(TyInteger::from_name) {
                    return Ty::integer(ty);
                }
                match expected.ty_as_nullable(self.ctx) {
                    Some(ety) => match ety.kind() {
                        TyKind::Integer(..) => ety.clone(),
                        TyKind::Char(_) => Ty::integer(TyInteger::U8),
                        TyKind::Pointer(_)
                        | TyKind::FunctionDef(_)
                        | TyKind::FunctionPointer(_)
                        | TyKind::Closure(_) => Ty::integer(TyInteger::USize),
                        _ => TyInfer::int_var(),
                    },
                    None => TyInfer::int_var(),
                }
            }
            Some(RsStubLiteralKind::Float { ty, .. }) => ty
                .and_then(TyFloat::from_name)
                .map(Ty::float)
                .or_else(|| {
                    expected
                        .ty_as_nullable(self.ctx)
                        .filter(|it| matches!(it.kind(), TyKind::Float(..)))
                })
                .unwrap_or_else(TyInfer::float_var),
            None => Ty::unknown(),
        }
    }

    fn infer_path_expr_type(&mut self, expr: &PsiNode<RsPathExpr>) -> Ty {
        let db = self.db();
        let Some(path) = expr.path(db) else {
            return Ty::unknown();
        };
        let resolve_variants = self.resolve_path_raw(&path);
        let context = any_element(expr);

        let all_assoc = resolve_variants
            .iter()
            .all(|it| matches!(it, AnyScopeEntry::AssocItem(_)));
        let filtered_variants = if all_assoc {
            let assoc_variants = resolve_variants
                .into_iter()
                .filter_map(|it| match it {
                    AnyScopeEntry::AssocItem(it) => Some(it),
                    _ => None,
                })
                .collect();
            let variants = self.filter_assoc_items(assoc_variants, &context);
            let fn_variants: Vec<PsiNode<RsFunction>> = variants
                .iter()
                .filter_map(|it| it.element.cast::<PsiNode<RsFunction>>())
                .collect();
            if variants.len() > 1 && fn_variants.len() == variants.len() && path.path(db).is_some()
            {
                if let Some(resolved) = self.collapse_to_trait(&fn_variants) {
                    if let RsAbstractableOwner::Trait(trait_) = resolved.owner(db) {
                        self.ctx.write_path(
                            expr,
                            variants
                                .iter()
                                .map(ResolvedPath::from_assoc_item_scope_entry)
                                .collect(),
                        );
                        let bound_variants: Vec<BoundElement<AnyRsGenericDeclaration>> = variants
                            .iter()
                            .filter_map(|it| {
                                it.element
                                    .cast::<AnyRsGenericDeclaration>()
                                    .map(|decl| BoundElement::with_subst(decl, it.subst.clone()))
                            })
                            .collect();
                        let subst = self.collapse_subst(&resolved, &bound_variants);
                        let scope_entry = AssocItemScopeEntry {
                            element: AnyRsAbstractable::from(resolved.clone()),
                            subst,
                            source: TraitImplSource::Collapsed(trait_),
                            ..variants[0].clone()
                        };
                        return self.instantiate_path(
                            &AnyRsElement::from(resolved),
                            &scope_entry,
                            expr,
                        );
                    }
                }
            }
            variants.into_iter().map(AnyScopeEntry::AssocItem).collect()
        } else {
            resolve_variants
        };

        let resolved_paths = filtered_variants
            .iter()
            .map(|it| match it {
                AnyScopeEntry::AssocItem(it) => ResolvedPath::from_assoc_item_scope_entry(it),
                AnyScopeEntry::Simple(it) => ResolvedPath::from_scope_entry(db, it, &context),
                AnyScopeEntry::WithVisibility(it) => {
                    ResolvedPath::from_scope_entry(db, it, &context)
                }
            })
            .collect();
        self.ctx.write_path(expr, resolved_paths);

        let [first] = filtered_variants.as_slice() else {
            return Ty::unknown();
        };
        self.instantiate_path(&first.element(), first, expr)
    }

    /// The resolve variants of a path in an expression, including associated items.
    fn resolve_path_raw(&self, path: &PsiNode<RsPath>) -> Vec<AnyScopeEntry> {
        let db = self.db();
        let name = RsReferenceElementBase::reference_name(path, db);
        collect_resolve_variants_as_scope_entries(db, name.as_deref(), |processor| {
            process_path_resolve_variants(db, Some(self.lookup), path, false, true, processor)
        })
    }

    /// This works for `String::from` where multiple impls of `From` trait found for `String`.
    fn collapse_to_trait(&self, elements: &[PsiNode<RsFunction>]) -> Option<PsiNode<RsFunction>> {
        let db = self.db();
        if elements.len() <= 1 {
            return None;
        }

        let traits: Vec<PsiNode<RsTraitItem>> = elements
            .iter()
            .filter_map(|it| match it.owner(db) {
                RsAbstractableOwner::Impl { impl_, .. } => {
                    impl_.trait_ref(db).and_then(|it| it.resolve_to_trait(db))
                }
                RsAbstractableOwner::Trait(trait_) => Some(trait_),
                _ => None,
            })
            .collect();

        if traits.len() == elements.len() && traits.iter().all(|it| *it == traits[0]) {
            let fn_name = elements[0].name(db);
            let functions = traits[0].expanded_members(db).functions();
            return single_or_none(functions.into_iter().filter(|it| it.name(db) == fn_name));
        }

        None
    }

    /// See test `test type arguments remap on collapse to trait`.
    fn collapse_subst(
        &self,
        parent_fn: &PsiNode<RsFunction>,
        variants: &[BoundElement<AnyRsGenericDeclaration>],
    ) -> Substitution {
        let db = self.db();
        let parent_fn = AnyRsGenericDeclaration::from(parent_fn.clone());

        let generics = parent_fn.generics(db);
        let mut type_subst: FxIndexMap<TyTypeParameter, Ty> = FxIndexMap::default();
        for function in variants {
            for (key, new_value) in generics.iter().zip(function.positional_type_arguments(db)) {
                let value = match type_subst.get(key) {
                    Some(old_value) if *old_value != new_value => {
                        TyInfer::ty_var(Some(Ty::from(key.clone())))
                    }
                    _ => new_value,
                };
                type_subst.insert(key.clone(), value);
            }
        }
        if let Some(self_ty) = variants
            .first()
            .and_then(|it| it.subst.get_ty_type_parameter(&TyTypeParameter::self_()))
        {
            type_subst.insert(TyTypeParameter::self_(), self_ty.clone());
        }

        let const_generics = parent_fn.const_generics(db);
        let mut const_subst = FxIndexMap::default();
        for function in variants {
            for (key, new_value) in const_generics
                .iter()
                .zip(function.positional_const_arguments(db))
            {
                let value = match const_subst.get(key) {
                    Some(old_value) if *old_value != new_value => {
                        Const::from(CtInferVar::new(Some(Const::from(key.clone()))))
                    }
                    _ => new_value,
                };
                const_subst.insert(key.clone(), value);
            }
        }

        // TODO: remap lifetimes
        Substitution::new(type_subst, FxIndexMap::default(), const_subst)
    }

    fn instantiate_path<E: ScopeEntry + Any>(
        &mut self,
        element: &AnyRsElement,
        scope_entry: &E,
        path_expr: &PsiNode<RsPathExpr>,
    ) -> Ty {
        let db = self.db();
        if let Some(impl_) = element.cast::<PsiNode<RsImplItem>>() {
            let impl_for_ty = impl_
                .type_reference(db)
                .map(|it| self.normalize_associated_types_in(&it.raw_type(db)))
                .unwrap_or_else(Ty::unknown);
            let item = match impl_for_ty.kind() {
                TyKind::Adt(adt) => AnyRsFieldsOwner::from_psi_node(adt.item.psi()),
                _ => None,
            };
            let ty = match item.and_then(|item| item.tuple_fields(db).map(|it| (item, it))) {
                Some((item, tuple_fields)) => self
                    .callable_ty(&tuple_fields, impl_for_ty.clone(), &item)
                    .substitute(&impl_for_ty.type_parameter_values(db)),
                None => impl_for_ty,
            };
            return self.normalize_associated_types_deeply(&ty);
        }

        let Some(path) = path_expr.path(db) else {
            return Ty::unknown();
        };

        let generic_declaration = element.cast::<AnyRsGenericDeclaration>();
        if let Some(declaration) = &generic_declaration {
            self.infer_const_argument_types(
                &declaration.const_parameters(db),
                &path.const_arguments(db),
            );
        }

        // `None::<u8>`: the arguments of a variant segment are those of its enum
        let generics_owner = match element.cast::<PsiNode<RsEnumVariant>>() {
            Some(variant) if path.syntax_node(db).type_argument_list().is_some() => {
                AnyRsElement::from(variant.parent_enum(db))
            }
            _ => element.clone(),
        };
        let subst = TyLowering::lower_path_generics(
            db,
            &path,
            generics_owner,
            scope_entry.subst(),
            &PathExprResolver::from_context(self.ctx),
            FxHashMap::default(),
        )
        .subst;

        let assoc_entry = as_assoc_item_scope_entry(scope_entry);
        let abstractable = element.cast::<AnyRsAbstractable>();
        let type_parameters = if let (Some(scope_entry), Some(abstractable)) =
            (assoc_entry, abstractable)
        {
            let (type_parameters, self_ty) = match abstractable.owner(db) {
                RsAbstractableOwner::Impl { impl_, .. } => {
                    let type_parameters = self.instantiate_bounds(&impl_.clone().into());
                    let self_ty = impl_
                        .type_reference(db)
                        .map(|it| it.raw_type(db).substitute(&type_parameters))
                        .unwrap_or_else(Ty::unknown);
                    if let Some(it) = subst.get_ty_type_parameter(&TyTypeParameter::self_()) {
                        let _ = self.ctx.combine_types(&self_ty, it);
                    }
                    (type_parameters, Some(self_ty))
                }
                RsAbstractableOwner::Trait(trait_) => {
                    let trait_declaration = AnyRsGenericDeclaration::from(trait_.clone());
                    let type_parameters = self.instantiate_bounds(&trait_declaration);
                    // UFCS - add predicate `Self : Trait<Args>`
                    let self_ty = subst
                        .get_ty_type_parameter(&TyTypeParameter::self_())
                        .cloned()
                        .unwrap_or_else(|| self.ctx.type_var_for_param(TyTypeParameter::self_()));
                    let new_subst = Substitution::new(
                        trait_declaration
                            .generics(db)
                            .into_iter()
                            .map(|it| (it.clone(), Ty::from(it)))
                            .collect(),
                        FxIndexMap::default(),
                        trait_declaration
                            .const_generics(db)
                            .into_iter()
                            .map(|it| (it.clone(), Const::from(it)))
                            .collect(),
                    );
                    let bound_trait =
                        BoundElement::with_subst(trait_, new_subst).substitute(&type_parameters);
                    let trait_ref = TraitRef::new(self_ty.clone(), bound_trait);
                    self.ctx.fulfill.register_predicate_obligation(
                        self.ctx,
                        Obligation::from_predicate(Predicate::trait_(trait_ref.clone())),
                    );
                    if matches!(
                        scope_entry.source,
                        TraitImplSource::Trait(_) | TraitImplSource::Collapsed(_)
                    ) {
                        self.ctx.register_path_refinement(path_expr, trait_ref);
                    }
                    (type_parameters, Some(self_ty))
                }
                _ => (Substitution::empty(), None),
            };

            match &generic_declaration {
                Some(declaration) => self.ctx.instantiate_bounds_rs_generic_declaration(
                    self.lookup,
                    declaration,
                    self_ty,
                    &type_parameters,
                ),
                None => type_parameters,
            }
        } else if let Some(variant) = element.cast::<PsiNode<RsEnumVariant>>() {
            self.instantiate_bounds(&variant.parent_enum(db).into())
        } else if let Some(declaration) = &generic_declaration {
            self.instantiate_bounds(declaration)
        } else {
            Substitution::empty()
        };

        self.unify_subst(&subst, &type_parameters);

        self.ctx
            .write_path_subst(path_expr, type_parameters.clone());

        let ty = if let Some(binding) = element.cast::<PsiNode<RsPatBinding>>() {
            self.ctx.get_binding_type(db, &binding)
        } else if let Some(declaration) = element.cast::<AnyRsTypeDeclarationElement>() {
            declaration.declared_type(db)
        } else if let Some(variant) = element.cast::<PsiNode<RsEnumVariant>>() {
            variant.parent_enum(db).declared_type(db)
        } else if let Some(function) = element.cast::<PsiNode<RsFunction>>() {
            Ty::from(TypeInferenceWalkerRsFunctionExt::type_(&function, db))
        } else if let Some(constant) = element.cast::<PsiNode<RsConstant>>() {
            raw_type_or_unknown(db, constant.type_reference(db))
        } else if let Some(parameter) = element.cast::<PsiNode<RsConstParameter>>() {
            raw_type_or_unknown(db, parameter.type_reference(db))
        } else if let Some(parameter) = element.cast::<PsiNode<RsSelfParameter>>() {
            parameter.type_of_value(db)
        } else {
            return Ty::unknown();
        };
        let ty = match element
            .cast::<AnyRsFieldsOwner>()
            .and_then(|item| item.tuple_fields(db).map(|it| (item, it)))
        {
            Some((item, tuple_fields)) => self.callable_ty(&tuple_fields, ty, &item),
            None => ty,
        };
        self.normalize_associated_types_deeply(&ty.substitute(&type_parameters))
    }

    /// The type of a tuple struct or tuple enum variant constructor, treated as a function.
    fn callable_ty(
        &self,
        tuple_fields: &PsiNode<RsTupleFields>,
        impl_for_ty: Ty,
        item: &AnyRsFieldsOwner,
    ) -> Ty {
        let db = self.db();
        let param_types = tuple_fields
            .tuple_field_decl_list(db)
            .into_iter()
            .map(|it| raw_type_or_unknown(db, it.type_reference(db)))
            .collect();
        let fn_sig = FnSig::new(param_types, impl_for_ty, Unsafety::Normal);
        let callable = match item {
            AnyRsFieldsOwner::EnumVariant(variant) => RsCallable::EnumVariant(variant.clone()),
            AnyRsFieldsOwner::StructItem(struct_) => RsCallable::StructItem(struct_.clone()),
        };
        Ty::from(TyFunctionDef::new(callable, fn_sig))
    }

    fn normalize_associated_types_in<T: TypeFoldable>(&self, ty: &T) -> T {
        let normalized = self.ctx.normalize_associated_types_in(self.lookup, ty, 0);
        self.ctx
            .fulfill
            .register_predicate_obligations(self.ctx, normalized.obligations);
        normalized.value
    }

    fn normalize_associated_types_deeply(&self, ty: &Ty) -> Ty {
        ty.fold_with(&mut AssociatedTypeNormalizer { walker: self })
    }

    fn instantiate_bounds(&self, declaration: &AnyRsGenericDeclaration) -> Substitution {
        self.ctx.instantiate_bounds_rs_generic_declaration(
            self.lookup,
            declaration,
            None,
            &Substitution::empty(),
        )
    }

    fn unify_subst(&self, subst1: &Substitution, subst2: &Substitution) {
        for (key, value1) in subst1.type_subst.iter() {
            if let Some(value2) = subst2.get_ty_type_parameter(key) {
                if *key != TyTypeParameter::self_()
                    && !matches!(value1.kind(), TyKind::TypeParameter(_) | TyKind::Unknown)
                {
                    let _ = self.ctx.combine_types(value2, value1);
                }
            }
        }
        for (key, const1) in subst1.const_subst.iter() {
            if let Some(const2) = subst2.get_ct_const_parameter(key) {
                if !matches!(
                    const1.kind(),
                    ConstKind::ConstParameter(_) | ConstKind::Unknown
                ) {
                    let _ = self.ctx.combine_consts(const2, const1);
                }
            }
        }
        // TODO take into account the lifetimes
    }

    fn infer_struct_literal_type(
        &mut self,
        expr: &PsiNode<RsStructLiteral>,
        expected: Expectation,
    ) -> Ty {
        let db = self.db();
        let body = expr.syntax_node(db).struct_literal_body();
        let fields = struct_literal_fields(db, expr);
        let update_expr = body.and_then(|it| it.expr()).map(PsiNode::new);

        let reference = expr.path(db).and_then(|it| it.reference(db));
        let bound_element = reference.as_ref().and_then(|reference| {
            let bound_element = reference.advanced_deep_resolve(db)?;
            let alias_generics = reference
                .resolve(db)
                .and_then(|it| it.cast::<PsiNode<RsTypeAlias>>())
                .map(|alias| fresh_generics(db, &AnyRsGenericDeclaration::from(alias)));
            Some(match alias_generics {
                Some(alias_generics) => BoundElement {
                    subst: bound_element.subst.substitute_in_values(&alias_generics),
                    ..bound_element
                },
                None => bound_element,
            })
        });

        let Some(BoundElement { element, subst, .. }) = bound_element else {
            for field in &fields {
                if let Some(field_expr) = field.syntax_node(db).expr() {
                    self.infer_type(&PsiNode::new(field_expr));
                }
            }
            // Handle struct update syntax { ..expression }
            if let Some(update_expr) = update_expr {
                self.infer_type(&update_expr);
            }
            return Ty::unknown();
        };

        let struct_item = element.cast::<PsiNode<RsStructItem>>();
        let enum_item = element
            .cast::<PsiNode<RsEnumVariant>>()
            .map(|it| it.parent_enum(db));
        let generic_declaration = struct_item
            .clone()
            .map(AnyRsGenericDeclaration::from)
            .or_else(|| enum_item.clone().map(AnyRsGenericDeclaration::from));

        let type_parameters = generic_declaration
            .map(|it| self.instantiate_bounds(&it))
            .unwrap_or_else(Substitution::empty);
        self.unify_subst(&subst, &type_parameters);
        if let Some(ty) = expected.only_has_ty(self.ctx) {
            self.unify_subst(&type_parameters, &ty.type_parameter_values(db));
        }

        let ty = match (&struct_item, &enum_item) {
            (Some(struct_item), _) => struct_item.declared_type(db),
            (None, Some(enum_item)) => enum_item.declared_type(db),
            (None, None) => Ty::unknown(),
        }
        .substitute(&type_parameters);

        self.infer_struct_type_arguments(expr, &type_parameters);

        if struct_item.is_some_and(|it| it.struct_kind(db) == RsStructKind::Union)
            && fields.len() != 1
        {
            let fixes = fields
                .iter()
                .map(|field| FixDescriptor::RemoveStructLiteralField {
                    field: field.clone(),
                    removing_field_name: format!("`{}`", field.text(db)),
                })
                .collect();
            self.ctx.add_diagnostic(RsDiagnostic::new(
                expr.node_key(),
                RsDiagnosticKind::UnionExprWithWrongFieldCount { fixes },
            ));
        }

        // Handle struct update syntax { ..expression }
        if let Some(update_expr) = update_expr {
            self.infer_type_coercable_to(&update_expr, ty.clone());
        }

        ty
    }

    fn infer_struct_type_arguments(
        &mut self,
        literal: &PsiNode<RsStructLiteral>,
        type_parameters: &Substitution,
    ) {
        let db = self.db();
        for field in struct_literal_fields(db, literal) {
            let field_ty = self
                .struct_literal_field_type(&field)
                .substitute(type_parameters);
            match field.syntax_node(db).expr() {
                Some(expr) => {
                    self.infer_type_coercable_to(&PsiNode::new(expr), field_ty);
                }
                None => {
                    let binding_ty = field
                        .resolve_to_binding(db)
                        .map(|it| self.ctx.get_binding_type(db, &it))
                        .unwrap_or_else(Ty::unknown);
                    self.coerce(&any_element(&field), binding_ty, field_ty);
                }
            }
        }
    }

    fn infer_tuple_expr_type(&mut self, expr: &PsiNode<RsTupleExpr>, expected: Expectation) -> Ty {
        let fields = expected.only_has_ty(self.ctx).and_then(|it| {
            match self.resolve_type_vars_with_obligations(&it).kind() {
                TyKind::Tuple(tuple) => Some(tuple.types.clone()),
                _ => None,
            }
        });
        let types = self.infer_expr_list(&expr.expr_list(self.db()), fields.as_deref());
        if types.is_empty() {
            Ty::unit()
        } else {
            Ty::from(TyTuple::new(types))
        }
    }

    fn infer_expr_list(&mut self, exprs: &[PsiNode<RsExpr>], expected: Option<&[Ty]>) -> Vec<Ty> {
        let extended = infinite_with_ty_unknown(expected.unwrap_or_default().iter().cloned());
        exprs
            .iter()
            .zip(extended)
            .map(|(expr, ty)| self.infer_type_coercable_to(expr, ty))
            .collect()
    }

    fn infer_cast_expr_type(&mut self, expr: &PsiNode<RsCastExpr>) -> Ty {
        let db = self.db();
        if let Some(inner) = expr.expr(db) {
            self.infer_type(&inner);
        }
        expr.type_reference(db)
            .map(|it| self.normalize_associated_types_in(&it.raw_type(db)))
            .unwrap_or_else(Ty::unknown)
    }

    fn infer_call_expr_type(&mut self, expr: &PsiNode<RsCallExpr>, expected: Expectation) -> Ty {
        let db = self.db();
        let lookup = self.lookup;
        let callee_expr = expr.expr(db);
        let base_ty = match &callee_expr {
            Some(callee_expr) => {
                let ty = self.infer_type(callee_expr);
                self.resolve_type_vars_with_obligations(&ty)
            }
            None => Ty::unknown(),
        };
        let mut coercion_sequence = lookup.coercion_sequence(base_ty.clone());
        let mut deref_ty = None;
        for ty in coercion_sequence.by_ref() {
            if let Some(it) = lookup.as_ty_function(&ty) {
                deref_ty = Some(it);
            }
        }
        self.ctx
            .fulfill
            .register_predicate_obligations(self.ctx, coercion_sequence.obligations());
        if let Some(callee_expr) = &callee_expr {
            self.ctx.apply_adjustments(
                &any_element(callee_expr),
                coercion_sequence.steps().to_adjustments(db, self.items()),
            );
        }

        if !base_ty.is_unknown() && deref_ty.is_none() {
            self.ctx
                .add_diagnostic(RsDiagnostic::expected_function(db, expr.clone()));
        }
        let arg_exprs = value_arguments(
            expr.syntax_node(db)
                .value_argument_list()
                .map(|it| it.expr_list()),
        );
        let callee_ty = match deref_ty {
            Some(it) => self.register(it),
            None => Ty::from(Self::unknown_ty_function(arg_exprs.len())),
        };
        let callee_ty = self
            .ctx
            .resolve_type_vars_if_possible(&self.normalize_associated_types_deeply(&callee_ty));
        let fn_sig = fn_sig_of(&callee_ty)
            .cloned()
            .unwrap_or_else(|| Self::unknown_ty_function(arg_exprs.len()).fn_sig);
        let expected_input_tys = self.expected_inputs_for_expected_output(
            &expected,
            &fn_sig.ret_type,
            &fn_sig.param_types,
        );
        self.infer_argument_types(&fn_sig.param_types, &expected_input_tys, &arg_exprs);
        fn_sig.ret_type
    }

    /// Unifies the output type with the expected type early, for more coercions and forward
    /// type information on the input expressions.
    fn expected_inputs_for_expected_output(
        &self,
        expected_ret: &Expectation,
        formal_ret: &Ty,
        formal_args: &[Ty],
    ) -> Vec<Ty> {
        let formal_ret = self.resolve_type_vars_with_obligations(formal_ret);
        let Some(ret_ty) = expected_ret.only_has_ty(self.ctx) else {
            return Vec::new();
        };
        // Rustc does `fudge` instead of `probe` here. But `fudge` seems useless in our
        // simplified type inference because we don't produce new type variables during
        // unification
        // https://github.com/rust-lang/rust/blob/50cf76c24bf6f266ca6d253a/compiler/rustc_infer/src/infer/fudge.rs#L98
        self.ctx.probe(|| {
            if self.ctx.combine_types(&ret_ty, &formal_ret).is_ok() {
                formal_args
                    .iter()
                    .map(|it| self.ctx.resolve_type_vars_if_possible(it))
                    .collect()
            } else {
                Vec::new()
            }
        })
    }

    fn infer_method_call_expr_type(
        &mut self,
        receiver: Ty,
        method_call: &PsiNode<RsMethodCall>,
        expected: Expectation,
    ) -> Ty {
        let db = self.db();
        let arg_exprs = value_arguments(
            method_call
                .syntax_node(db)
                .value_argument_list()
                .map(|it| it.expr_list()),
        );
        let callee = {
            let variants = resolve_method_call_reference_with_receiver_type(
                db,
                self.lookup,
                &receiver,
                method_call,
            );
            let callee = self.pick_single_method(&receiver, variants.clone(), method_call);
            // If we failed to resolve ambiguity just write the all possible methods
            let variants_for_display = match &callee {
                Some(callee) => vec![callee.to_method_resolve_variant(db)],
                None => variants.clone(),
            };
            self.ctx
                .write_resolved_method(method_call, variants_for_display);

            callee.or_else(|| variants.first().map(MethodPick::from))
        };
        let Some(callee) = callee else {
            let method_type = Self::unknown_ty_function(arg_exprs.len());
            let param_types = method_type.fn_sig.param_types;
            self.infer_argument_types(&param_types, &param_types, &arg_exprs);
            return method_type.fn_sig.ret_type;
        };

        self.ctx
            .fulfill
            .register_predicate_obligations(self.ctx, callee.obligations.clone());

        let mut adjustments = callee.deref_steps.to_adjustments(db, self.items());
        let last_deref_ty = adjustments
            .last()
            .map(|it| it.target.clone())
            .unwrap_or_else(|| receiver.clone());
        if let Some(AutorefOrPtrAdjustment::Autoref { mutability, unsize }) =
            callee.autoref_or_ptr_adjustment
        {
            adjustments.push(Adjustment::borrow_reference(TyReference::new(
                last_deref_ty.clone(),
                mutability,
            )));
            if unsize {
                match last_deref_ty.kind() {
                    TyKind::Array(array) => {
                        let unsized_ty = Ty::from(TySlice::new(array.base.clone()));
                        adjustments.push(Adjustment::unsize(Ty::from(TyReference::new(
                            unsized_ty, mutability,
                        ))));
                    }
                    _ => tracing::error!(
                        "AutorefOrPtrAdjustment's unsize flag should only be set for array ty, \
                         found `{last_deref_ty:?}`"
                    ),
                }
            }
        }
        self.ctx
            .apply_adjustments(&any_element(&method_call.receiver(db)), adjustments);

        let callee_declaration = AnyRsGenericDeclaration::from(callee.element.clone());
        let const_arguments = method_call.const_arguments(db);
        self.infer_const_argument_types(&callee_declaration.const_parameters(db), &const_arguments);

        let new_subst = self.ctx.instantiate_method_owner_substitution_method_pick(
            self.lookup,
            &callee,
            Some(method_call),
        );
        let new_subst = self.ctx.instantiate_bounds_rs_generic_declaration(
            self.lookup,
            &callee_declaration,
            Some(callee.formal_self_ty.clone()),
            &new_subst,
        );

        let type_subst: FxIndexMap<TyTypeParameter, Ty> = callee_declaration
            .type_parameters(db)
            .iter()
            .map(|it| TyTypeParameter::named(db, it))
            .zip(
                method_call
                    .type_arguments(db)
                    .iter()
                    .map(|it| it.raw_type(db)),
            )
            .collect();

        let resolver = PathExprResolver::from_context(self.ctx);
        let const_subst = callee_declaration
            .const_parameters(db)
            .iter()
            .zip(&const_arguments)
            .map(|(parameter, psi_value)| {
                let expected_ty = parameter
                    .type_reference(db)
                    .map(|it| self.normalize_associated_types_in(&it.raw_type(db)))
                    .unwrap_or_else(Ty::unknown);
                let value = psi_value.to_const(db, &expected_ty, Some(&resolver));
                (CtConstParameter::new(db, parameter), value)
            })
            .collect();

        let fn_subst = Substitution::new(type_subst, FxIndexMap::default(), const_subst);
        self.unify_subst(&fn_subst, &new_subst);

        let method_type = self.normalize_associated_types_deeply(
            &Ty::from(TypeInferenceWalkerRsFunctionExt::type_(&callee.element, db))
                .substitute(&new_subst),
        );
        let fn_sig = fn_sig_of(&method_type)
            .cloned()
            .unwrap_or_else(|| Self::unknown_ty_function(arg_exprs.len() + 1).fn_sig);
        // Drop the first parameter type because it's the type of `self`, and it doesn't have a
        // value in the argument list.
        let formal_input_tys = fn_sig.param_types.get(1..).unwrap_or_default();
        let expected_input_tys = if !callee.element.is_async(db) {
            self.expected_inputs_for_expected_output(&expected, &fn_sig.ret_type, formal_input_tys)
        } else {
            Vec::new()
        };
        self.infer_argument_types(formal_input_tys, &expected_input_tys, &arg_exprs);
        self.ctx
            .write_resolved_method_subst(method_call, new_subst, method_type);

        fn_sig.ret_type
    }

    fn filter_assoc_items<T: AssocCallee>(
        &self,
        variants: Vec<T>,
        context: &AnyRsElement,
    ) -> Vec<T> {
        let db = self.db();
        let containing_mod = context.containing_mod(db);
        let variants = if variants.len() < 2 {
            variants
        } else {
            // 1. filter traits that are not imported
            TypeInferenceMarks::METHOD_PICK_TRAIT_SCOPE.hit();
            let mut trait_to_callee: FxIndexMap<PsiNode<RsTraitItem>, Vec<T>> =
                FxIndexMap::default();
            let mut filtered = Vec::new();
            for callee in &variants {
                match callee.source().required_trait_in_scope(db) {
                    Some(trait_) => trait_to_callee
                        .entry(trait_)
                        .or_default()
                        .push(callee.clone()),
                    // inherent impl
                    None => filtered.push(callee.clone()),
                }
            }
            for trait_ in filter_in_scope(
                db,
                trait_to_callee.keys().cloned().collect::<Vec<_>>(),
                context,
            ) {
                if let Some(callees) = trait_to_callee.swap_remove(&trait_) {
                    filtered.extend(callees);
                }
            }
            if filtered.is_empty() {
                TypeInferenceMarks::METHOD_PICK_TRAITS_OUT_OF_SCOPE.hit();
                variants
            } else {
                filtered
            }
        };
        // 2. filter non-visible (private) items
        let variants = single_or_filter(variants, |callee| {
            let source = callee.source();
            !matches!(source, TraitImplSource::ExplicitImpl(_))
                || !source.is_inherent()
                || containing_mod
                    .as_ref()
                    .is_none_or(|it| callee.is_visible_from(db, it))
        });
        // 3. Filter methods by trait bounds (try to select all obligations for each impl)
        single_or_filter(variants, |callee| {
            TypeInferenceMarks::METHOD_PICK_CHECK_BOUNDS.hit();
            self.ctx
                .can_evaluate_bounds(self.lookup, callee.source(), callee.self_ty())
        })
    }

    fn pick_single_method(
        &self,
        receiver: &Ty,
        variants: Vec<MethodResolveVariant>,
        method_call: &PsiNode<RsMethodCall>,
    ) -> Option<MethodPick> {
        let db = self.db();
        let items = self.items();
        let list = self.filter_assoc_items(variants, &any_element(method_call));

        // 4. Pick results matching receiver type
        TypeInferenceMarks::METHOD_PICK_DEREF_ORDER.hit();

        let mut autoderef = self.lookup.coercion_sequence(receiver.clone());

        let pick = |autoderef: &Autoderef<'_, '_>, ty: &Ty, borrow: Option<Mutability>| {
            let matching: Vec<&MethodResolveVariant> = list
                .iter()
                .filter(|it| {
                    it.element.self_parameter(db).is_some_and(|self_parameter| {
                        self_parameter_type_of_value(db, &self_parameter, &it.self_ty) == *ty
                    })
                })
                .collect();
            if matching.is_empty() {
                return Vec::new();
            }
            let autoderef_steps = autoderef.steps();
            let autoref_or_ptr_adjustment =
                borrow.map(|mutability| AutorefOrPtrAdjustment::Autoref {
                    mutability,
                    unsize: autoderef_steps
                        .last()
                        .is_some_and(|it| it.get_kind(db, items) == AutoderefKind::ArrayToSlice),
                });
            let autoderef_obligations = autoderef.obligations();
            matching
                .into_iter()
                .map(|it| {
                    MethodPick::from_with_method_self_ty(
                        it,
                        ty.clone(),
                        autoderef_steps.clone(),
                        autoref_or_ptr_adjustment,
                        autoderef_obligations.clone(),
                    )
                })
                .collect::<Vec<_>>()
        };

        // https://github.com/rust-lang/rust/blob/a646c912/src/librustc_typeck/check/method/probe.rs#L885
        let mut picked = None;
        while let Some(ty) = autoderef.next() {
            let mut picks = pick(&autoderef, &ty, None);
            // TODO do something with lifetimes
            if picks.is_empty() {
                let ref_ty = Ty::from(TyReference::new(ty.clone(), Mutability::Immutable));
                picks = pick(&autoderef, &ref_ty, Some(Mutability::Immutable));
            }
            if picks.is_empty() {
                let ref_ty = Ty::from(TyReference::new(ty.clone(), Mutability::Mutable));
                picks = pick(&autoderef, &ref_ty, Some(Mutability::Mutable));
            }
            if !picks.is_empty() {
                picked = Some(picks);
                break;
            }
        }
        let mut picked = picked.unwrap_or_else(|| match list.as_slice() {
            [single] => vec![MethodPick::from(single)],
            _ => Vec::new(),
        });

        match picked.len() {
            0 => None,
            1 => picked.pop(),
            _ => {
                // 5. Try to collapse multiple resolved methods of the same trait, e.g.
                // ```rust
                // trait Foo<T> { fn foo(&self, _: T) {} }
                // impl Foo<Bar> for S { fn foo(&self, _: Bar) {} }
                // impl Foo<Baz> for S { fn foo(&self, _: Baz) {} }
                // ```
                // In this case `picked` list contains 2 function defined in 2 impls.
                // We want to collapse them into the single function defined in the trait.
                // Specific impl will be selected later according to the method parameter type.
                let elements: Vec<PsiNode<RsFunction>> =
                    picked.iter().map(|it| it.element.clone()).collect();
                let function = self.collapse_to_trait(&elements)?;
                TypeInferenceMarks::METHOD_PICK_COLLAPSE_TRAITS.hit();
                let RsAbstractableOwner::Trait(trait_) = function.owner(db) else {
                    return None;
                };
                let first = picked.swap_remove(0);
                Some(MethodPick {
                    element: function,
                    source: TraitImplSource::Collapsed(trait_),
                    obligations: Vec::new(),
                    ..first
                })
            }
        }
    }

    fn unknown_ty_function(arity: usize) -> TyFunctionPointer {
        TyFunctionPointer::new(FnSig::new(
            vec![Ty::unknown(); arity],
            Ty::unknown(),
            Unsafety::Normal,
        ))
    }

    fn infer_argument_types(
        &mut self,
        formal_input_tys: &[Ty],
        expected_input_tys: &[Ty],
        arg_exprs: &[PsiNode<RsExpr>],
    ) {
        let db = self.db();
        // We do this just like rustc, and comments copied from rustc too

        // We do this in a pretty awful way: first we typecheck any arguments
        // that are not closures, then we typecheck the closures. This is so
        // that we have more information about the types of arguments when we
        // typecheck the functions.
        for check_lambdas in [false, true] {
            // More awful hacks: before we check argument types, try to do
            // an "opportunistic" vtable resolution of any trait bounds on
            // the call. This helps coercions.
            if check_lambdas {
                self.select_obligations_where_possible();
            }

            for (index, expr) in arg_exprs.iter().enumerate() {
                let is_lambda = unwrap_paren_exprs(db, expr).kind() == SyntaxKind::LAMBDA_EXPR;
                if is_lambda != check_lambdas {
                    continue;
                }

                let formal_input_ty = formal_input_tys
                    .get(index)
                    .cloned()
                    .unwrap_or_else(Ty::unknown);
                let expected_input_ty = expected_input_tys
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| formal_input_ty.clone());

                let expectation = Expectation::rvalue_hint(db, expected_input_ty);
                let inferred_ty = self.infer_expr_type(expr, expectation.clone(), Needs::None);
                let coerced_ty = self.resolve_type_vars_with_obligations(
                    &expectation
                        .only_has_ty(self.ctx)
                        .unwrap_or_else(|| formal_input_ty.clone()),
                );
                self.coerce(&any_element(expr), inferred_ty, coerced_ty.clone());
                let _ = self.ctx.combine_types(&formal_input_ty, &coerced_ty);
            }
        }
    }

    pub fn infer_const_argument_types(
        &mut self,
        const_parameters: &[PsiNode<RsConstParameter>],
        const_arguments: &[AnyRsElement],
    ) {
        let db = self.db();
        for (index, argument) in const_arguments.iter().enumerate() {
            let ty = const_parameters
                .get(index)
                .and_then(|it| it.type_reference(db))
                .map(|it| self.normalize_associated_types_in(&it.raw_type(db)))
                .unwrap_or_else(Ty::unknown);
            if let Some(expr) = argument.cast::<PsiNode<RsExpr>>() {
                self.infer_type_coercable_to(&expr, ty);
            } else if let Some(path_type) = argument.cast::<PsiNode<RsPathType>>() {
                let type_reference = path_type
                    .path(db)
                    .and_then(|it| it.reference(db))
                    .and_then(|it| it.resolve(db))
                    .and_then(|definition| {
                        if let Some(constant) = definition.cast::<PsiNode<RsConstant>>() {
                            constant
                                .type_reference(db)
                                .filter(|_| constant.is_const(db))
                        } else if let Some(parameter) =
                            definition.cast::<PsiNode<RsConstParameter>>()
                        {
                            parameter.type_reference(db)
                        } else {
                            None
                        }
                    });
                let argument_ty = type_reference
                    .map(|it| self.normalize_associated_types_in(&it.raw_type(db)))
                    .unwrap_or_else(Ty::unknown);
                self.coerce(argument, argument_ty, ty);
            }
        }
    }

    fn infer_field_expr_type(&mut self, receiver: Ty, field_lookup: &PsiNode<RsFieldLookup>) -> Ty {
        let db = self.db();
        let lookup = self.lookup;
        let syntax = field_lookup.syntax_node(db);
        if syntax.identifier().is_some_and(|it| it.text() == "await")
            && field_lookup.is_at_least_edition_2018(db)
        {
            return self.register(lookup.lookup_future_output_ty(&receiver, false));
        }

        let variants =
            resolve_field_lookup_reference_with_receiver_type(db, lookup, &receiver, field_lookup);
        self.ctx.write_resolved_field(
            field_lookup,
            variants.iter().map(|it| it.element.clone()).collect(),
        );
        let receiver_expr = field_lookup.parent_dot_expr(db).expr(db);
        let Some(field) = variants.into_iter().next() else {
            let mut autoderef = lookup.coercion_sequence(receiver);
            while let Some(ty) = autoderef.next() {
                let TyKind::Tuple(tuple) = ty.kind() else {
                    continue;
                };
                self.ctx
                    .fulfill
                    .register_predicate_obligations(self.ctx, autoderef.obligations());
                if let Some(receiver_expr) = &receiver_expr {
                    self.ctx.apply_adjustments(
                        &any_element(receiver_expr),
                        autoderef.steps().to_adjustments(db, self.items()),
                    );
                }
                let Some(field_index) = syntax
                    .integer_literal()
                    .and_then(|it| it.text().parse::<usize>().ok())
                else {
                    return Ty::unknown();
                };
                return tuple
                    .types
                    .get(field_index)
                    .cloned()
                    .unwrap_or_else(Ty::unknown);
            }
            return Ty::unknown();
        };
        self.ctx
            .fulfill
            .register_predicate_obligations(self.ctx, field.obligations.clone());
        if let Some(receiver_expr) = &receiver_expr {
            self.ctx.apply_adjustments(
                &any_element(receiver_expr),
                field.deref_steps.to_adjustments(db, self.items()),
            );
        }

        let raw = raw_type_or_unknown(
            db,
            field
                .element
                .cast::<AnyRsFieldDecl>()
                .and_then(|it| it.type_reference(db)),
        );
        self.normalize_associated_types_deeply(
            &raw.substitute(&field.self_ty.type_parameter_values(db)),
        )
    }

    fn infer_dot_expr_type(&mut self, expr: &PsiNode<RsDotExpr>, expected: Expectation) -> Ty {
        let db = self.db();
        let receiver = match expr.expr(db) {
            Some(receiver) => self.infer_type(&receiver),
            None => Ty::unknown(),
        };
        let receiver = self.resolve_type_vars_with_obligations(&receiver);
        let syntax = expr.syntax_node(db);
        if let Some(method_call) = syntax.method_call() {
            self.infer_method_call_expr_type(receiver, &PsiNode::new(method_call), expected)
        } else if let Some(field_lookup) = syntax.field_lookup() {
            self.infer_field_expr_type(receiver, &PsiNode::new(field_lookup))
        } else {
            Ty::unknown()
        }
    }

    fn infer_loop_expr_type(&mut self, expr: &PsiNode<RsLoopExpr>) -> Ty {
        if let Some(block) = expr.block(self.db()) {
            self.infer_block_type(&block, Expectation::NoExpectation, false);
        }
        self.infer_labeled_expr_type(
            &AnyRsLabeledExpression::from(expr.clone()),
            Ty::never(),
            false,
        )
    }

    fn infer_labeled_expr_type(
        &mut self,
        expr: &AnyRsLabeledExpression,
        base_type: Ty,
        match_only_by_label: bool,
    ) -> Ty {
        let db = self.db();
        let ctx = self.ctx;
        let mut returning_types = vec![base_type];
        let label = if RsLabeledExpression::block(expr, db).is_none_or(|it| !it.is_stub_based()) {
            expr.label_decl(db).and_then(|it| it.name(db))
        } else {
            None
        };

        if label.is_some() || !match_only_by_label {
            expr.process_break_exprs(
                db,
                label.as_deref(),
                match_only_by_label,
                &mut |break_expr| {
                    returning_types.push(
                        break_expr
                            .expr(db)
                            .map(|it| ctx.get_expr_type(&it))
                            .unwrap_or_else(Ty::unit),
                    );
                },
            );
        }
        self.get_more_complete_type(&returning_types)
    }

    fn infer_for_expr_type(&mut self, expr: &PsiNode<RsForExpr>) -> Ty {
        let db = self.db();
        let expr_ty = match expr.expr(db) {
            Some(iterable) => self.infer_type(&iterable),
            None => Ty::unknown(),
        };
        let expr_ty = self.resolve_type_vars_with_obligations(&expr_ty);
        let item_ty = match self.lookup.find_iterator_item_type(&expr_ty) {
            Some(it) => self.register(it),
            None => Ty::unknown(),
        };
        let item_ty = self.resolve_type_vars_with_obligations(&item_ty);
        if let Some(pat) = expr.syntax_node(db).pat() {
            self.extract_pat_bindings(&PsiNode::new(pat), item_ty);
        }
        if let Some(block) = expr.block(db) {
            self.infer_block_type(&block, Expectation::NoExpectation, false);
        }
        Ty::unit()
    }

    fn infer_while_expr_type(&mut self, expr: &PsiNode<RsWhileExpr>) -> Ty {
        let db = self.db();
        if let Some(condition) = expr.syntax_node(db).condition().and_then(|it| it.expr()) {
            self.infer_expr_type_expected_ty(&PsiNode::new(condition), Some(Ty::bool()));
        }
        if let Some(block) = expr.block(db) {
            self.infer_block_type(&block, Expectation::NoExpectation, false);
        }
        Ty::unit()
    }

    fn infer_match_expr_type(&mut self, expr: &PsiNode<RsMatchExpr>, expected: Expectation) -> Ty {
        let db = self.db();
        let matching_expr_ty = match expr.expr(db) {
            Some(matching_expr) => self.infer_type(&matching_expr),
            None => Ty::unknown(),
        };
        let matching_expr_ty = self.resolve_type_vars_with_obligations(&matching_expr_ty);
        let arms = expr.arms(db);
        let mut arm_exprs = Vec::new();
        for arm in &arms {
            let arm = arm.syntax_node(db);
            if let Some(pat) = arm.pat() {
                self.extract_pat_bindings(&PsiNode::new(pat), matching_expr_ty.clone());
            }
            if let Some(arm_expr) = arm.expr().map(PsiNode::new) {
                self.infer_expr_type(&arm_expr, expected.clone(), Needs::None);
                arm_exprs.push(arm_expr);
            }
            if let Some(guard) = arm.match_arm_guard().and_then(|it| it.expr()) {
                self.infer_expr_type_expected_ty(&PsiNode::new(guard), Some(Ty::bool()));
            }
        }

        let arm_tys: Vec<Ty> = arm_exprs
            .iter()
            .map(|it| self.ctx.get_expr_type(it))
            .collect();
        self.get_more_complete_type(&arm_tys)
    }

    fn infer_unary_expr_type(&mut self, expr: &PsiNode<RsUnaryExpr>, expected: Expectation) -> Ty {
        let db = self.db();
        let Some(inner_expr) = expr.expr(db) else {
            return Ty::unknown();
        };
        match expr.operator_type(db) {
            UnaryOperator::Ref => self.infer_ref_type(
                &inner_expr,
                expected,
                Mutability::Immutable,
                BorrowKind::Ref,
            ),
            UnaryOperator::RefMut => {
                self.infer_ref_type(&inner_expr, expected, Mutability::Mutable, BorrowKind::Ref)
            }
            UnaryOperator::RawRefConst => self.infer_ref_type(
                &inner_expr,
                expected,
                Mutability::Immutable,
                BorrowKind::Raw,
            ),
            UnaryOperator::RawRefMut => {
                self.infer_ref_type(&inner_expr, expected, Mutability::Mutable, BorrowKind::Raw)
            }
            UnaryOperator::Deref => self.infer_deref_expr_type(expr, &inner_expr),
            UnaryOperator::Minus | UnaryOperator::Not => {
                self.infer_expr_type(&inner_expr, expected, Needs::None)
            }
            UnaryOperator::Box => {
                let box_ = self.items().box_(db);
                let expected_inner = expected
                    .ty_as_nullable(self.ctx)
                    .and_then(|ty| match ty.kind() {
                        TyKind::Adt(adt) if box_.as_ref() == Some(&adt.item) => {
                            adt.type_arguments.first().cloned()
                        }
                        _ => None,
                    })
                    .map(|it| Expectation::rvalue_hint(db, it))
                    .unwrap_or(Expectation::NoExpectation);
                let inner_ty = self.infer_expr_type(&inner_expr, expected_inner, Needs::None);
                make_box(db, self.items(), inner_ty)
            }
        }
    }

    fn infer_prefix_inc_expr_type(
        &mut self,
        expr: &PsiNode<RsPrefixIncExpr>,
        expected: Expectation,
    ) -> Ty {
        match expr.expr(self.db()) {
            Some(inner) => self.infer_expr_type(&inner, expected, Needs::None),
            None => Ty::unknown(),
        }
    }

    fn infer_postfix_inc_expr_type(
        &mut self,
        expr: &PsiNode<RsPostfixIncExpr>,
        expected: Expectation,
    ) -> Ty {
        match expr.expr(self.db()) {
            Some(inner) => self.infer_expr_type(&inner, expected, Needs::None),
            None => Ty::unknown(),
        }
    }

    fn infer_postfix_dec_expr_type(
        &mut self,
        expr: &PsiNode<RsPostfixDecExpr>,
        expected: Expectation,
    ) -> Ty {
        match expr.expr(self.db()) {
            Some(inner) => self.infer_expr_type(&inner, expected, Needs::None),
            None => Ty::unknown(),
        }
    }

    fn infer_deref_expr_type(
        &mut self,
        expr: &PsiNode<RsUnaryExpr>,
        operand_expr: &PsiNode<RsExpr>,
    ) -> Ty {
        let db = self.db();
        // expectation must NOT be used for deref
        let operand_ty = self.infer_type(operand_expr);
        let operand_ty = self.resolve_type_vars_with_obligations(&operand_ty);
        if let Some((ty, _)) = operand_ty.builtin_deref(db, Some(self.items()), true) {
            return ty;
        }
        let Some(overloaded_deref) = self.lookup.deref(&operand_ty) else {
            if !operand_ty.is_unknown() {
                self.ctx.add_diagnostic(RsDiagnostic::new(
                    expr.node_key(),
                    RsDiagnosticKind::DerefError { ty: operand_ty },
                ));
            }
            return Ty::unknown();
        };
        // Adjust self type before calling `Deref::deref`
        self.ctx.apply_adjustment(
            &any_element(operand_expr),
            Adjustment::borrow_reference(TyReference::new(operand_ty, Mutability::Immutable)),
        );
        self.ctx.write_overloaded_operator(&as_expr(expr));
        self.register(overloaded_deref)
    }

    fn infer_ref_type(
        &mut self,
        expr: &PsiNode<RsExpr>,
        expected: Expectation,
        mutable: Mutability,
        kind: BorrowKind,
    ) -> Ty {
        let db = self.db();
        let hint = match expected.only_has_ty(self.ctx) {
            Some(ty) => {
                let referenced = match ty.kind() {
                    TyKind::Reference(it) => Some(it.referenced.clone()),
                    TyKind::Pointer(it) => Some(it.referenced.clone()),
                    _ => None,
                };
                match referenced {
                    Some(referenced) => {
                        let is_place = match expr.kind() {
                            SyntaxKind::PATH_EXPR | SyntaxKind::INDEX_EXPR => true,
                            SyntaxKind::UNARY_EXPR => {
                                downcast::<RsUnaryExpr>(expr).operator_type(db)
                                    == UnaryOperator::Deref
                            }
                            SyntaxKind::DOT_EXPR => downcast::<RsDotExpr>(expr)
                                .syntax_node(db)
                                .field_lookup()
                                .is_some(),
                            _ => false,
                        };
                        if is_place {
                            Expectation::ExpectHasType(referenced)
                        } else {
                            Expectation::rvalue_hint(db, referenced)
                        }
                    }
                    None => Expectation::NoExpectation,
                }
            }
            None => Expectation::NoExpectation,
        };

        let ty = self.infer_expr_type(expr, hint, Needs::maybe_mut_place(mutable));

        // TODO infer the actual lifetime
        match kind {
            BorrowKind::Ref => Ty::from(TyReference::new(ty, mutable)),
            BorrowKind::Raw => Ty::from(TyPointer::new(ty, mutable)),
        }
    }

    fn infer_if_expr_type(&mut self, expr: &PsiNode<RsIfExpr>, expected: Expectation) -> Ty {
        let db = self.db();
        let syntax = expr.syntax_node(db);
        if let Some(condition) = syntax.condition().and_then(|it| it.expr()) {
            self.infer_expr_type_expected_ty(&PsiNode::new(condition), Some(Ty::bool()));
        }
        let mut block_tys = Vec::new();
        if let Some(block) = expr.block(db) {
            block_tys.push(self.infer_block_type(&block, expected.clone(), false));
        }
        let else_branch = syntax.else_branch();
        if let Some(else_branch) = &else_branch {
            if let Some(if_expr) = else_branch.if_expr() {
                block_tys.push(self.infer_expr_type(
                    &PsiNode::new(RsExpr::IfExpr(if_expr)),
                    expected.clone(),
                    Needs::None,
                ));
            }
            if let Some(block) = else_branch.block() {
                block_tys.push(self.infer_block_type(&PsiNode::new(block), expected, false));
            }
        }
        if else_branch.is_none() {
            Ty::unit()
        } else {
            self.get_more_complete_type(&block_tys)
        }
    }

    fn infer_binary_expr_type(&mut self, expr: &PsiNode<RsBinaryExpr>) -> Ty {
        let db = self.db();
        let op = expr.operator_type(db);
        let Some(left) = expr.left(db) else {
            return Ty::unknown();
        };
        let right = expr.right(db);
        let lhs_needs = if matches!(op, BinaryOperator::Assignment(_)) {
            Needs::MutPlace
        } else {
            Needs::None
        };
        let lhs_type = self.infer_expr_type(&left, Expectation::NoExpectation, lhs_needs);
        let lhs_type = self.resolve_type_vars_with_obligations(&lhs_type);
        let (rhs_type, ret_ty) = match op {
            BinaryOperator::Bool(BoolOp::Equality(_) | BoolOp::Comparison(_)) => {
                let rhs_type_var = TyInfer::ty_var(None);
                self.enforce_overloaded_binop_types(&lhs_type, &rhs_type_var, op);
                let rhs_type = self.infer_rhs_type_coercable_to(right.as_ref(), rhs_type_var);

                let lhs_adjustment = Adjustment::borrow_reference(TyReference::new(
                    lhs_type.clone(),
                    Mutability::Immutable,
                ));
                self.ctx
                    .apply_adjustment(&any_element(&left), lhs_adjustment);

                let rhs_adjustment = Adjustment::borrow_reference(TyReference::new(
                    rhs_type.clone(),
                    Mutability::Immutable,
                ));
                if let Some(right) = &right {
                    self.ctx
                        .apply_adjustment(&any_element(right), rhs_adjustment);
                }

                (rhs_type, Ty::bool())
            }
            BinaryOperator::Bool(BoolOp::Logic(_)) => {
                let rhs_type = self.infer_rhs_type_coercable_to(right.as_ref(), lhs_type.clone());
                (rhs_type, Ty::bool())
            }
            BinaryOperator::Arithmetic(arithmetic_op) => {
                let rhs_type_var = TyInfer::ty_var(None);
                let ret_ty = match self.lookup.find_arithmetic_binary_expr_output_type(
                    &lhs_type,
                    &rhs_type_var,
                    arithmetic_op,
                ) {
                    Some(it) => self.register(it),
                    None => Ty::unknown(),
                };
                let rhs_type = self.infer_rhs_type_coercable_to(right.as_ref(), rhs_type_var);
                (rhs_type, ret_ty)
            }
            BinaryOperator::Assignment(AssignmentOp::ArithmeticAssignment(_)) => {
                let rhs_type_var = TyInfer::ty_var(None);
                self.enforce_overloaded_binop_types(&lhs_type, &rhs_type_var, op);
                let rhs_type = self.infer_rhs_type_coercable_to(right.as_ref(), rhs_type_var);

                let lhs_adjustment = Adjustment::borrow_reference(TyReference::new(
                    lhs_type.clone(),
                    Mutability::Mutable,
                ));
                self.ctx
                    .apply_adjustment(&any_element(&left), lhs_adjustment);

                (rhs_type, Ty::unit())
            }
            BinaryOperator::Assignment(AssignmentOp::Eq) => {
                let rhs_type = match &right {
                    Some(right) => self.infer_type_coercable_to(right, lhs_type.clone()),
                    None => Ty::unknown(),
                };
                (rhs_type, Ty::unit())
            }
        };

        if op != BinaryOperator::Assignment(AssignmentOp::Eq)
            && self.is_builtin_binop(&lhs_type, &rhs_type, op)
        {
            let builtin_ret_ty = self.enforce_builtin_binop_types(&lhs_type, &rhs_type, op);
            if !matches!(
                op,
                BinaryOperator::Assignment(AssignmentOp::ArithmeticAssignment(_))
            ) {
                let _ = self.ctx.combine_types(&builtin_ret_ty, &ret_ty);
            }
        }

        ret_ty
    }

    /// The type of the right operand coerced to `expected`, with type variables resolved.
    fn infer_rhs_type_coercable_to(&mut self, right: Option<&PsiNode<RsExpr>>, expected: Ty) -> Ty {
        let rhs_type = match right {
            Some(right) => self.infer_type_coercable_to(right, expected),
            None => Ty::unknown(),
        };
        self.resolve_type_vars_with_obligations(&rhs_type)
    }

    /// `op` is an overloadable operator.
    fn enforce_overloaded_binop_types(&self, lhs_type: &Ty, rhs_type: &Ty, op: BinaryOperator) {
        if let Some(obligation) = self.select_overloaded_op(lhs_type, rhs_type, op) {
            self.ctx
                .fulfill
                .register_predicate_obligation(self.ctx, obligation);
        }
    }

    /// `op` is an overloadable operator.
    fn select_overloaded_op(
        &self,
        lhs_type: &Ty,
        rhs_type: &Ty,
        op: BinaryOperator,
    ) -> Option<Obligation> {
        let db = self.db();
        let trait_ = overloadable_operator(op)?.find_trait(db, self.items())?;
        let trait_ref = TraitRef::new(lhs_type.clone(), trait_.with_subst(db, &[rhs_type.clone()]));
        Some(Obligation::from_predicate(Predicate::trait_(trait_ref)))
    }

    fn is_builtin_binop(&self, lhs_type: &Ty, rhs_type: &Ty, op: BinaryOperator) -> bool {
        match op.category() {
            Some(BinOpCategory::Shortcircuit) => true,
            Some(BinOpCategory::Shift) => lhs_type.is_integral() && rhs_type.is_integral(),
            Some(BinOpCategory::Math) => {
                lhs_type.is_integral() && rhs_type.is_integral()
                    || lhs_type.is_float() && rhs_type.is_float()
            }
            Some(BinOpCategory::Bitwise) => {
                lhs_type.is_integral() && rhs_type.is_integral()
                    || lhs_type.is_float() && rhs_type.is_float()
                    || matches!(lhs_type.kind(), TyKind::Bool(_))
                        && matches!(rhs_type.kind(), TyKind::Bool(_))
            }
            Some(BinOpCategory::Comparison) => lhs_type.is_scalar() && rhs_type.is_scalar(),
            None => false,
        }
    }

    fn enforce_builtin_binop_types(&self, lhs_type: &Ty, rhs_type: &Ty, op: BinaryOperator) -> Ty {
        match op.category() {
            Some(BinOpCategory::Shortcircuit) => {
                let _ = self.ctx.combine_types(lhs_type, &Ty::bool());
                Ty::bool()
            }
            Some(BinOpCategory::Shift) => lhs_type.clone(),
            Some(BinOpCategory::Math | BinOpCategory::Bitwise) => {
                let _ = self.ctx.combine_types(lhs_type, rhs_type);
                lhs_type.clone()
            }
            Some(BinOpCategory::Comparison) => {
                let _ = self.ctx.combine_types(lhs_type, rhs_type);
                Ty::bool()
            }
            None => Ty::unknown(),
        }
    }

    fn infer_try_expr_type(&mut self, expr: &PsiNode<RsTryExpr>) -> Ty {
        let db = self.db();
        let base = match expr.expr(db) {
            Some(inner) => self.infer_type(&inner),
            None => Ty::unknown(),
        };
        let base = self.resolve_type_vars_with_obligations(&base);
        let TyKind::Adt(adt) = base.kind() else {
            return Ty::unknown();
        };
        let items = self.items();
        if items.result(db).as_ref() == Some(&adt.item)
            || items.option(db).as_ref() == Some(&adt.item)
        {
            TypeInferenceMarks::QUESTION_OPERATOR.hit();
            return adt
                .type_arguments
                .first()
                .cloned()
                .unwrap_or_else(Ty::unknown);
        }
        let Some(try_item) = items.try_(db) else {
            return Ty::unknown();
        };
        let Some(ok_type) = find_try_output_type(db, &try_item) else {
            return Ty::unknown();
        };
        let projection = TyProjection::value_of_with_trait(
            db,
            base.clone(),
            BoundElement::new(try_item),
            BoundElement::new(ok_type),
        );
        self.register(
            self.ctx
                .normalize_associated_types_in(self.lookup, &Ty::from(projection), 0),
        )
    }

    fn infer_range_type(&mut self, expr: &PsiNode<RsRangeExpr>) -> Ty {
        let db = self.db();
        let exprs = expr.expr_list(db);
        let syntax = expr.syntax_node(db);
        let dot2 = syntax.dotdot();
        let dot3 = syntax.dotdotdot().or_else(|| syntax.dotdoteq());

        let (range_name, index_type) = if let Some(dot2) = dot2 {
            match exprs.as_slice() {
                [] => ("RangeFull", None),
                [e] => {
                    let range_name = if e.text_range().start() < dot2.text_range().start() {
                        "RangeFrom"
                    } else {
                        "RangeTo"
                    };
                    (range_name, Some(self.infer_type(e)))
                }
                [e1, e2] => {
                    let ty1 = self.infer_type(e1);
                    let ty2 = self.infer_type(e2);
                    ("Range", Some(self.get_more_complete_type_pair(ty1, ty2)))
                }
                _ => return Ty::unknown(),
            }
        } else if let Some(dot3) = dot3 {
            match exprs.as_slice() {
                [e] => {
                    if e.text_range().start() < dot3.text_range().start() {
                        return Ty::unknown();
                    }
                    ("RangeToInclusive", Some(self.infer_type(e)))
                }
                [e1, e2] => {
                    let ty1 = self.infer_type(e1);
                    let ty2 = self.infer_type(e2);
                    (
                        "RangeInclusive",
                        Some(self.get_more_complete_type_pair(ty1, ty2)),
                    )
                }
                _ => return Ty::unknown(),
            }
        } else {
            return Ty::unknown();
        };

        find_range_ty(db, self.items(), range_name, index_type)
    }

    fn infer_index_expr_type(&mut self, expr: &PsiNode<RsIndexExpr>) -> Ty {
        let db = self.db();
        let lookup = self.lookup;
        let items = self.items();
        let container_expr = expr.container_expr(db);
        let Some(index_expr) = expr.index_expr(db) else {
            return Ty::unknown();
        };

        let container_type = self.infer_type(&container_expr);
        let index_type = self.infer_type(&index_expr);
        let index_type = self.ctx.resolve_type_vars_if_possible(&index_type);

        let mut autoderef = lookup.coercion_sequence(container_type.clone());
        let mut output = None;
        while let Some(ty) = autoderef.next() {
            if let Some(it) = lookup.find_index_output_type(&ty, &index_type) {
                output = Some(it);
                break;
            }
        }
        let Some(output) = output else {
            return Ty::unknown();
        };
        let result = self.register(output);
        if result.is_unknown() {
            return Ty::unknown();
        }

        self.ctx
            .fulfill
            .register_predicate_obligations(self.ctx, autoderef.obligations());

        let steps = autoderef.steps();
        let last_step = steps.last();
        let adjusted_ty = last_step.map_or(container_type, |it| it.to.clone());
        let mut adjustments = steps.to_adjustments(db, items);
        if !is_builtin_index(
            &adjusted_ty,
            &self.ctx.resolve_type_vars_if_possible(&index_type),
        ) {
            adjustments.push(Adjustment::borrow_reference(TyReference::new(
                adjusted_ty,
                Mutability::Immutable,
            )));
            if let Some(last_step) =
                last_step.filter(|it| it.get_kind(db, items) == AutoderefKind::ArrayToSlice)
            {
                adjustments.push(Adjustment::unsize(Ty::from(TyReference::new(
                    last_step.to.clone(),
                    Mutability::Immutable,
                ))));
            }
            self.ctx.write_overloaded_operator(&as_expr(expr));
        }
        self.ctx
            .apply_adjustments(&any_element(&container_expr), adjustments);
        result
    }

    fn infer_macro_expr_type(
        &mut self,
        macro_expr: &PsiNode<RsMacroExpr>,
        expected: Expectation,
    ) -> Ty {
        let db = self.db();
        let items = self.items();
        let Some(macro_call) = macro_expr.macro_call(db) else {
            return Ty::unknown();
        };

        let definition = macro_call.resolve_to_macro(db);
        if definition.is_some_and(|it| it.containing_crate(db).origin() != PackageOrigin::Stdlib) {
            self.infer_child_exprs_recursively(&macro_call.upcast());
            return self.infer_macro_as_expr(&macro_call, expected);
        }

        let name = macro_call.macro_name(db);
        let syntax = macro_call.syntax_node(db);
        if let Some(expr_argument) = syntax.expr_macro_argument() {
            let Some(argument) = expr_argument.expr() else {
                return Ty::unknown();
            };
            let ty = self.infer_type(&PsiNode::new(argument));
            return if name == "dbg" { ty } else { Ty::unknown() };
        }

        if let Some(vec_argument) = syntax.vec_macro_argument() {
            let vec = items.vec(db);
            let expected_elem_ty =
                expected
                    .ty_as_nullable(self.ctx)
                    .and_then(|ty| match ty.kind() {
                        TyKind::Adt(adt) if vec.as_ref() == Some(&adt.item) => {
                            adt.type_arguments.first().cloned()
                        }
                        _ => None,
                    });
            let exprs: Vec<PsiNode<RsExpr>> = vec_argument.expr_list().map(PsiNode::new).collect();
            let element_type = if vec_argument.semicolon().is_some() {
                // vec![value; repeat]
                match exprs.first() {
                    Some(value_expr) => {
                        if let Some(repeat_expr) = exprs.get(1) {
                            self.infer_type_coercable_to(
                                repeat_expr,
                                Ty::integer(TyInteger::USize),
                            );
                        }
                        match &expected_elem_ty {
                            Some(expected_elem_ty) => {
                                self.infer_type_coercable_to(value_expr, expected_elem_ty.clone())
                            }
                            None => self.infer_type(value_expr),
                        }
                    }
                    None => Ty::unknown(),
                }
            } else {
                // vec![value1, value2, value3]
                let element_types: Vec<Ty> = exprs
                    .iter()
                    .map(|it| self.infer_expr_type_expected_ty(it, expected_elem_ty.clone()))
                    .collect();
                let element_type = if element_types.is_empty() {
                    TyInfer::ty_var(None)
                } else {
                    self.get_more_complete_type(&element_types)
                };

                match expected_elem_ty {
                    Some(expected_elem_ty)
                        if self
                            .ctx
                            .try_coerce(self.lookup, &element_type, &expected_elem_ty)
                            .is_ok() =>
                    {
                        expected_elem_ty
                    }
                    _ => element_type,
                }
            };
            return find_vec_for_element_ty(db, items, element_type);
        }

        self.infer_child_exprs_recursively(&macro_call.upcast());
        if syntax.assert_macro_argument().is_some() {
            return Ty::unit();
        }
        if syntax.format_macro_argument().is_some() {
            return self.infer_format_macro(&macro_call, expected);
        }
        if syntax.include_macro_argument().is_some() {
            return self.infer_include_macro(&macro_call);
        }
        let str_ref = || Ty::from(TyReference::new(Ty::str(), Mutability::Immutable));
        match name.as_str() {
            "env" | "concat" | "file" | "stringify" | "module_path" => str_ref(),
            "option_env" => find_option_for_element_ty(db, items, str_ref()),
            "line" | "column" => Ty::integer(TyInteger::U32),
            "cfg" => Ty::bool(),
            "offset_of" => {
                self.infer_macro_as_expr(&macro_call, Expectation::NoExpectation);
                Ty::integer(TyInteger::USize)
            }
            _ => self.infer_macro_as_expr(&macro_call, expected),
        }
    }

    fn infer_include_macro(&self, macro_call: &PsiNode<RsMacroCall>) -> Ty {
        match macro_call.macro_name(self.db()).as_str() {
            "include_str" => Ty::from(TyReference::new(Ty::str(), Mutability::Immutable)),
            "include_bytes" => Ty::from(TyReference::new(
                Ty::from(TyArray::new(Ty::integer(TyInteger::U8), Const::unknown())),
                Mutability::Immutable,
            )),
            _ => Ty::unknown(),
        }
    }

    fn infer_macro_as_expr(
        &mut self,
        macro_call: &PsiNode<RsMacroCall>,
        expected: Expectation,
    ) -> Ty {
        match macro_call.expansion(self.db()) {
            Some(MacroExpansion {
                kind: MacroExpansionKind::Expr { expr },
                ..
            }) => self.infer_expr_type(&expr, expected, Needs::None),
            _ => Ty::unknown(),
        }
    }

    fn infer_format_macro(
        &mut self,
        macro_call: &PsiNode<RsMacroCall>,
        expected: Expectation,
    ) -> Ty {
        let db = self.db();
        let inferred_ty = self.infer_macro_as_expr(macro_call, expected);
        let name = macro_call.macro_name(db);
        match name.as_str() {
            _ if name.contains("print") => Ty::unit(),
            "format" => declared_type_of(db, self.items().string(db)),
            "format_args" => declared_type_of(db, self.items().arguments(db)),
            "unimplemented" | "unreachable" | "panic" => Ty::never(),
            _ => inferred_ty,
        }
    }

    fn infer_child_exprs_recursively(&mut self, psi: &PsiNode<RsNode>) {
        if let Some(expr) = psi.cast::<RsExpr>() {
            self.infer_type(&expr);
            return;
        }
        for child in psi.syntax(self.db()).children() {
            self.infer_child_exprs_recursively(&PsiNode::new(RsNode::from(child)));
        }
    }

    fn infer_lambda_expr_type(
        &mut self,
        expr: &PsiNode<RsLambdaExpr>,
        expected: Expectation,
    ) -> Ty {
        let db = self.db();
        let params = expr.value_parameters(db);
        let expected_fn_sig = expected
            .ty_as_nullable(self.ctx)
            .and_then(|it| self.deduce_lambda_type(&it))
            .and_then(|it| fn_sig_of(&it).cloned())
            .unwrap_or_else(|| {
                FnSig::new(
                    params.iter().map(|_| TyInfer::ty_var(None)).collect(),
                    Ty::unknown(),
                    Unsafety::Normal,
                )
            });
        let mut param_types = Vec::with_capacity(params.len());
        for (expected_arg, param) in
            infinite_with_ty_unknown(expected_fn_sig.param_types.iter().cloned()).zip(&params)
        {
            let param_ty = param
                .type_reference(db)
                .map(|it| self.normalize_associated_types_in(&it.raw_type(db)))
                .unwrap_or(expected_arg);
            if let Some(pat) = param.syntax_node(db).pat() {
                self.extract_pat_bindings(&PsiNode::new(pat), param_ty.clone());
            }
            param_types.push(param_ty);
        }
        let is_async = expr.is_async(db);
        let expected_ret_ty = expr
            .ret_type(db)
            .and_then(|it| it.type_reference(db))
            .map(|it| self.normalize_associated_types_in(&it.raw_type(db)))
            .or_else(|| {
                let ret_ty = &expected_fn_sig.ret_type;
                if is_async {
                    self.expected_future_output(ret_ty)
                } else {
                    Some(ret_ty.clone()).filter(|it| !it.is_unknown())
                }
            });
        let is_fresh_ret_ty = expected_ret_ty.is_none();
        let ret_ty = expected_ret_ty.unwrap_or_else(|| TyInfer::ty_var(None));

        let mut lambda_body_context =
            RsTypeInferenceWalker::new(self.ctx, self.lookup, ret_ty.clone());
        if let Some(body) = expr.expr(db) {
            lambda_body_context.infer_lambda_body(&body);
        }
        let is_default_ret_ty = is_fresh_ret_ty
            && matches!(
                ret_ty.kind(),
                TyKind::Infer(TyInfer::TyVar(var)) if !self.ctx.is_type_var_affected(var)
            );
        let actual_ret_ty = if is_default_ret_ty {
            Ty::unit()
        } else {
            ret_ty
        };

        match lambda_body_context.yield_ty {
            None => {
                let ret_ty = if is_async {
                    self.items().make_future(db, actual_ret_ty)
                } else {
                    actual_ret_ty
                };
                Ty::from(TyClosure::new(
                    expr.clone(),
                    FnSig::new(param_types, ret_ty, Unsafety::Normal),
                ))
            }
            Some(yield_ty) => make_generator(db, self.items(), yield_ty, actual_ret_ty),
        }
    }

    /// The output an async lambda body is expected to have when the lambda is expected to return
    /// `expected_ret_ty`: the `Output` of an expected `impl Future`, e.g. of an `AsyncFn` bound.
    fn expected_future_output(&self, expected_ret_ty: &Ty) -> Option<Ty> {
        let db = self.db();
        let expected_ret_ty = self.ctx.resolve_type_vars_if_possible(expected_ret_ty);
        let TyKind::Anon(anon) = expected_ret_ty.kind() else {
            return None;
        };
        let future_trait = self.items().future(db)?;
        let output = future_trait.find_associated_type(db, "Output")?;
        anon.traits
            .iter()
            .find(|it| it.element == future_trait)?
            .assoc
            .get(&output)
            .filter(|it| !it.is_unknown())
            .cloned()
    }

    /// The function type (`TyFunctionDef`, `TyFunctionPointer` or `TyClosure`) a lambda is
    /// expected to have.
    fn deduce_lambda_type(&self, expected: &Ty) -> Option<Ty> {
        let db = self.db();
        let items = self.items();
        let is_fn_trait = |trait_: &PsiNode<RsTraitItem>| items.is_fn_like_trait(db, trait_);
        match expected.kind() {
            TyKind::Infer(TyInfer::TyVar(_)) => self
                .ctx
                .fulfill
                .pending_obligations()
                .into_iter()
                .find_map(|it| match it.obligation.predicate {
                    Predicate::Trait { trait_, .. }
                        if trait_.self_ty == *expected && is_fn_trait(&trait_.trait_.element) =>
                    {
                        Some(trait_)
                    }
                    _ => None,
                })
                .and_then(|it| self.lookup.as_ty_function_bound_element(&it.trait_)),
            TyKind::TraitObject(trait_object) => trait_object
                .traits
                .iter()
                .find(|it| is_fn_trait(&it.element))
                .or_else(|| trait_object.traits.first())
                .and_then(|it| self.lookup.as_ty_function_bound_element(it)),
            TyKind::FunctionDef(_) | TyKind::FunctionPointer(_) | TyKind::Closure(_) => {
                Some(expected.clone())
            }
            TyKind::Anon(anon) => anon
                .traits
                .iter()
                .find(|it| is_fn_trait(&it.element))
                .and_then(|it| self.lookup.as_ty_function_bound_element(it)),
            _ => None,
        }
    }

    fn infer_array_type(&mut self, expr: &PsiNode<RsArrayExpr>, expected: Expectation) -> Ty {
        let db = self.db();
        let expected_elem_ty = expected
            .ty_as_nullable(self.ctx)
            .and_then(|ty| match ty.kind() {
                TyKind::Array(array) => Some(array.base.clone()),
                TyKind::Slice(slice) => Some(slice.element_type.clone()),
                _ => None,
            });
        let (element_type, size) = if expr.syntax_node(db).semicolon().is_some() {
            // It is "repeat expr", e.g. `[1; 5]`
            let element_type = match (expr.initializer(db), &expected_elem_ty) {
                (Some(initializer), Some(expected_elem_ty)) => {
                    self.infer_type_coercable_to(&initializer, expected_elem_ty.clone())
                }
                (Some(initializer), None) => self.infer_type(&initializer),
                (None, _) => return Ty::from(TySlice::new(Ty::unknown())),
            };
            let size_expr = expr.size_expr(db);
            let usize = Ty::integer(TyInteger::USize);
            let size = match size_expr {
                Some(size_expr) => {
                    self.infer_expr_type_expected_ty(&size_expr, Some(usize.clone()));
                    let resolver = PathExprResolver::from_context(self.ctx);
                    size_expr.evaluate(db, &usize, Some(&resolver))
                }
                None => Const::unknown(),
            };
            (element_type, size)
        } else {
            let element_types: Option<Vec<Ty>> = expr.array_elements(db).map(|elements| {
                elements
                    .iter()
                    .map(|it| {
                        self.infer_expr_type(
                            it,
                            Expectation::maybe_has_type(expected_elem_ty.clone()),
                            Needs::None,
                        )
                    })
                    .collect()
            });
            let size = match &element_types {
                Some(element_types) => usize_const(element_types.len()),
                None => Const::unknown(),
            };
            let element_types = element_types.unwrap_or_default();
            if element_types.is_empty() {
                return Ty::from(TyArray::new(
                    TyInfer::ty_var(None),
                    size.fold_ct_const_parameter_with(|it| {
                        Const::from(CtInferVar::new(Some(Const::from(it.clone()))))
                    }),
                ));
            }

            let element_type = self.get_more_complete_type(&element_types);
            let inferred_ty = match expected_elem_ty {
                Some(expected_elem_ty)
                    if self
                        .ctx
                        .try_coerce(self.lookup, &element_type, &expected_elem_ty)
                        .is_ok() =>
                {
                    expected_elem_ty
                }
                _ => element_type,
            };
            (inferred_ty, size)
        };

        Ty::from(TyArray::new(element_type, size))
    }

    fn infer_yield_expr_type(&mut self, expr: &PsiNode<RsYieldExpr>) -> Ty {
        let yielded = expr.expr(self.db());
        match self.yield_ty.clone() {
            None => {
                let yield_ty = yielded.map(|it| self.infer_type(&it));
                self.yield_ty = yield_ty;
            }
            Some(old_yield_ty) => {
                if let Some(yielded) = yielded {
                    self.infer_type_coercable_to(&yielded, old_yield_ty);
                }
            }
        }
        Ty::unit()
    }

    fn infer_ret_expr_type(&mut self, expr: &PsiNode<RsRetExpr>) -> Ty {
        if let Some(returned) = expr.expr(self.db()) {
            let return_ty = self.return_ty.clone();
            self.infer_type_coercable_to(&returned, return_ty);
        }
        Ty::never()
    }

    fn infer_break_expr_type(&mut self, expr: &PsiNode<RsBreakExpr>) -> Ty {
        if let Some(value) = expr.expr(self.db()) {
            self.infer_type(&value);
        }
        Ty::never()
    }

    fn infer_let_expr_type(&mut self, let_expr: &PsiNode<RsLetExpr>) -> Ty {
        let db = self.db();
        let expr_ty = let_expr.expr(db).map(|it| {
            let ty = self.infer_type(&it);
            // A diverging scrutinee (`if let Some(x) = return`) is coerced to the type of the
            // pattern, which is then inferred from the pattern itself.
            let ty = if ty.is_never() {
                let pat_ty = TyInfer::ty_var(None);
                self.coerce(&any_element(&it), ty, pat_ty.clone());
                pat_ty
            } else {
                ty
            };
            self.resolve_type_vars_with_obligations(&ty)
        });
        if let Some(pat) = let_expr.syntax_node(db).pat() {
            self.extract_pat_bindings(&PsiNode::new(pat), expr_ty.unwrap_or_else(Ty::unknown));
        }
        Ty::bool()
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

/// A method or an associated item candidate, filtered by [`RsTypeInferenceWalker`] the same way
/// whether it comes from a path or from a method call.
trait AssocCallee: Clone {
    fn self_ty(&self) -> &Ty;

    fn source(&self) -> &TraitImplSource;

    fn is_visible_from(&self, db: &RoverDb, mod_: &AnyRsMod) -> bool;
}

impl AssocCallee for AssocItemScopeEntry {
    fn self_ty(&self) -> &Ty {
        &self.self_ty
    }

    fn source(&self) -> &TraitImplSource {
        &self.source
    }

    fn is_visible_from(&self, db: &RoverDb, mod_: &AnyRsMod) -> bool {
        self.element.is_visible_from(db, mod_)
    }
}

impl AssocCallee for MethodResolveVariant {
    fn self_ty(&self) -> &Ty {
        &self.self_ty
    }

    fn source(&self) -> &TraitImplSource {
        &self.source
    }

    fn is_visible_from(&self, db: &RoverDb, mod_: &AnyRsMod) -> bool {
        self.element.is_visible_from(db, mod_)
    }
}

/// Normalizes the associated types of every type it folds.
struct AssociatedTypeNormalizer<'w, 'a, 'db> {
    walker: &'w RsTypeInferenceWalker<'a, 'db>,
}

impl TypeFolder for AssociatedTypeNormalizer<'_, '_, '_> {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        self.walker.normalize_associated_types_in(&ty)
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

pub trait TypeInferenceWalkerRsSelfParameterExt {
    /// The type of `self` inside the function.
    fn type_of_value(&self, db: &RoverDb) -> Ty;
}

impl TypeInferenceWalkerRsSelfParameterExt for PsiNode<RsSelfParameter> {
    fn type_of_value(&self, db: &RoverDb) -> Ty {
        let self_type = TypeInferenceWalkerRsFunctionExt::self_type(&self.parent_function(db), db)
            .unwrap_or_else(Ty::unknown);
        self_parameter_type_of_value(db, self, &self_type)
    }
}

fn self_parameter_type_of_value(
    db: &RoverDb,
    self_parameter: &PsiNode<RsSelfParameter>,
    self_type: &Ty,
) -> Ty {
    if self_parameter.is_explicit_type(db) {
        // self: Self, self: &Self, self: &mut Self, self: Box<Self>
        let formal_self_ty = raw_type_or_unknown(db, self_parameter.type_reference(db));
        let owner_impl_ty = match self_parameter.parent_function(db).owner(db) {
            RsAbstractableOwner::Impl { impl_, .. } => {
                impl_.type_reference(db).map(|it| it.raw_type(db))
            }
            _ => None,
        };
        return match owner_impl_ty {
            // In `impl`s, `Self` type has already been replaced with `impl`'s formal self ty.
            // Let's replace it to the actual receiver type
            Some(owner_impl_ty) => formal_self_ty.fold_with(&mut SelfTypeReplacer {
                owner_impl_ty,
                self_type: self_type.clone(),
            }),
            None => {
                let subst = FxIndexMap::from_iter([(TyTypeParameter::self_(), self_type.clone())]);
                formal_self_ty.substitute(&subst.to_type_subst())
            }
        };
    }

    // self, &self, &mut self
    if self_parameter.is_ref(db) {
        Ty::from(TyReference {
            referenced: self_type.clone(),
            mutability: self_parameter.mutability(db),
            region: self_parameter.lifetime(db).resolve(db),
            aliased_by: None,
        })
    } else {
        self_type.clone()
    }
}

/// Replaces the types equivalent to the formal self type of an impl with the actual receiver
/// type.
struct SelfTypeReplacer {
    owner_impl_ty: Ty,
    self_type: Ty,
}

impl TypeFolder for SelfTypeReplacer {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        if ty.is_equivalent_to(Some(&self.owner_impl_ty)) {
            self.self_type.clone()
        } else {
            ty.super_fold_with(self)
        }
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

pub fn is_builtin_index(base_type: &Ty, index_type: &Ty) -> bool {
    matches!(base_type.kind(), TyKind::Array(_) | TyKind::Slice(_))
        && matches!(index_type.kind(), TyKind::Integer(TyInteger::USize, _))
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

/// Fresh inference variables for the type and const parameters of `declaration`.
fn fresh_generics(db: &RoverDb, declaration: &AnyRsGenericDeclaration) -> Substitution {
    let type_subst = declaration
        .generics(db)
        .into_iter()
        .map(|it| {
            let var = TyInfer::ty_var(Some(Ty::from(it.clone())));
            (it, var)
        })
        .collect();
    let const_subst = declaration
        .const_generics(db)
        .into_iter()
        .map(|it| {
            let var = Const::from(CtInferVar::new(Some(Const::from(it.clone()))));
            (it, var)
        })
        .collect();
    Substitution::new(type_subst, FxIndexMap::default(), const_subst)
}

fn struct_literal_fields(
    db: &RoverDb,
    literal: &PsiNode<RsStructLiteral>,
) -> Vec<PsiNode<RsStructLiteralField>> {
    literal
        .syntax_node(db)
        .struct_literal_body()
        .map(|body| body.struct_literal_field_list().map(PsiNode::new).collect())
        .unwrap_or_default()
}

fn value_arguments(exprs: Option<impl Iterator<Item = RsExpr>>) -> Vec<PsiNode<RsExpr>> {
    exprs
        .map(|exprs| exprs.map(PsiNode::new).collect())
        .unwrap_or_default()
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

/// The overloadable operator `op` is, if it is one.
fn overloadable_operator(op: BinaryOperator) -> Option<AnyOverloadableBinaryOperator> {
    Some(match op {
        BinaryOperator::Arithmetic(op) => AnyOverloadableBinaryOperator::Arithmetic(op),
        BinaryOperator::Bool(BoolOp::Equality(op)) => AnyOverloadableBinaryOperator::Equality(op),
        BinaryOperator::Bool(BoolOp::Comparison(op)) => {
            AnyOverloadableBinaryOperator::Comparison(op)
        }
        BinaryOperator::Assignment(AssignmentOp::ArithmeticAssignment(op)) => {
            AnyOverloadableBinaryOperator::ArithmeticAssignment(op)
        }
        BinaryOperator::Bool(BoolOp::Logic(_)) | BinaryOperator::Assignment(AssignmentOp::Eq) => {
            return None;
        }
    })
}

/// The associated item scope entry `entry` is, if it is one.
fn as_assoc_item_scope_entry<E: Any>(entry: &E) -> Option<&AssocItemScopeEntry> {
    let entry: &dyn Any = entry;
    entry.downcast_ref::<AssocItemScopeEntry>().or_else(|| {
        match entry.downcast_ref::<AnyScopeEntry>() {
            Some(AnyScopeEntry::AssocItem(it)) => Some(it),
            _ => None,
        }
    })
}

/// The only item of `iter`, `None` if it is empty or has more than one item.
fn single_or_none<T>(mut iter: impl Iterator<Item = T>) -> Option<T> {
    let first = iter.next()?;
    iter.next().is_none().then_some(first)
}

/// `list` itself if it has less than two items, the items matching `predicate` otherwise.
fn single_or_filter<T>(list: Vec<T>, mut predicate: impl FnMut(&T) -> bool) -> Vec<T> {
    if list.len() < 2 {
        list
    } else {
        list.into_iter().filter(|it| predicate(it)).collect()
    }
}

#[cfg(test)]
mod tests {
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
