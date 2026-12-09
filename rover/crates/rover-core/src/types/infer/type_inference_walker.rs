//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/infer/TypeInferenceWalker.kt

use std::any::Any;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsArrayExpr, RsBinaryExpr, RsBlock, RsBlockExpr, RsBreakExpr, RsCallExpr, RsCastExpr,
    RsConstParameter, RsDotExpr, RsExpr, RsFieldLookup, RsForExpr, RsFunction, RsIfExpr,
    RsIndexExpr, RsLambdaExpr, RsLetExpr, RsLitExpr, RsLoopExpr, RsMacroCall, RsMacroExpr,
    RsMatchExpr, RsMethodCall, RsPat, RsPatField, RsPathExpr, RsPostfixDecExpr, RsPostfixIncExpr,
    RsPrefixIncExpr, RsRangeExpr, RsReplCodeFragmentElement, RsRetExpr, RsSelfParameter, RsStmt,
    RsStructLiteral, RsStructLiteralField, RsTryExpr, RsTupleExpr, RsTupleFields, RsUnaryExpr,
    RsWhileExpr, RsYieldExpr,
};

use crate::psi::element::{AnyRsElement, PsiNode, RsNode};
use crate::psi::ext::{AnyRsFieldsOwner, AnyRsGenericDeclaration, AnyRsLabeledExpression};
use crate::resolve::impl_lookup::TraitImplSource;
use crate::resolve::ref_::MethodResolveVariant;
use crate::resolve::scope_entry::ScopeEntry;
use crate::resolve::{AssocItemScopeEntry, ImplLookup, KnownItems};
use crate::types::bound_element::BoundElement;
use crate::types::consts::const_::{BinaryOperator, Const, ConstKind};
use crate::types::infer::expectation::Expectation;
use crate::types::infer::fulfillment::Obligation;
use crate::types::infer::type_inference::{
    MethodPick, ResolvedPath, RsInferenceContext, RsInferenceData, TyWithObligations, TypeError,
};
use crate::types::substitution::Substitution;
use crate::types::ty::{
    AnyRsStructOrEnumItemElement, BorrowKind, Mutability, Ty, TyFunctionDef, TyFunctionPointer,
    TyInfer, TyInteger, TyKind, TypeFoldable, TypeFolder,
};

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
        todo!()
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
        todo!()
    }

    fn infer_try_block_expr_type(
        &mut self,
        block_expr: &PsiNode<RsBlockExpr>,
        expected: Expectation,
    ) -> Ty {
        todo!()
    }

    fn infer_async_block_expr_type(
        &mut self,
        block_expr: &PsiNode<RsBlockExpr>,
        expected: Expectation,
    ) -> Ty {
        todo!()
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
        todo!()
    }

    pub fn infer_repl_code_fragment(&mut self, element: &PsiNode<RsReplCodeFragmentElement>) {
        todo!()
    }

    /// Returns `true` if the statement is always diverging.
    fn process_statement(&mut self, psi: &PsiNode<RsStmt>) -> bool {
        todo!()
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
        todo!()
    }

    pub fn infer_type_coercable_to(&mut self, expr: &PsiNode<RsExpr>, expected: Ty) -> Ty {
        todo!()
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
        todo!()
    }

    fn check_type_mismatch(
        &mut self,
        result: &TypeError,
        element: &AnyRsElement,
        inferred: Ty,
        expected: Ty,
    ) {
        todo!()
    }

    /// Another awful hack: check that inner expressions did not annotated as an error to
    /// disallow annotation intersections. This should be done in a different way.
    fn report_type_mismatch(&mut self, element: &AnyRsElement, expected: Ty, inferred: Ty) {
        todo!()
    }

    fn infer_lit_expr_type(&mut self, expr: &PsiNode<RsLitExpr>, expected: Expectation) -> Ty {
        todo!()
    }

    fn infer_path_expr_type(&mut self, expr: &PsiNode<RsPathExpr>) -> Ty {
        todo!()
    }

    /// This works for `String::from` where multiple impls of `From` trait found for `String`.
    fn collapse_to_trait(&self, elements: &[PsiNode<RsFunction>]) -> Option<PsiNode<RsFunction>> {
        todo!()
    }

    /// See test `test type arguments remap on collapse to trait`.
    fn collapse_subst(
        &self,
        parent_fn: &PsiNode<RsFunction>,
        variants: &[BoundElement<AnyRsGenericDeclaration>],
    ) -> Substitution {
        todo!()
    }

    fn instantiate_path<E: ScopeEntry + Any>(
        &mut self,
        element: &AnyRsElement,
        scope_entry: &E,
        path_expr: &PsiNode<RsPathExpr>,
    ) -> Ty {
        todo!()
    }

    /// The type of a tuple struct or tuple enum variant constructor, treated as a function.
    fn callable_ty(
        &self,
        tuple_fields: &PsiNode<RsTupleFields>,
        impl_for_ty: Ty,
        item: &AnyRsFieldsOwner,
    ) -> Ty {
        todo!()
    }

    fn normalize_associated_types_in<T: TypeFoldable>(&self, ty: &T) -> T {
        let normalized = self.ctx.normalize_associated_types_in(self.lookup, ty, 0);
        self.ctx
            .fulfill
            .register_predicate_obligations(self.ctx, normalized.obligations);
        normalized.value
    }

    fn unify_subst(&self, subst1: &Substitution, subst2: &Substitution) {
        todo!()
    }

    fn infer_struct_literal_type(
        &mut self,
        expr: &PsiNode<RsStructLiteral>,
        expected: Expectation,
    ) -> Ty {
        todo!()
    }

    fn infer_struct_type_arguments(
        &mut self,
        literal: &PsiNode<RsStructLiteral>,
        type_parameters: &Substitution,
    ) {
        todo!()
    }

    fn infer_tuple_expr_type(&mut self, expr: &PsiNode<RsTupleExpr>, expected: Expectation) -> Ty {
        todo!()
    }

    fn infer_expr_list(&mut self, exprs: &[PsiNode<RsExpr>], expected: Option<&[Ty]>) -> Vec<Ty> {
        todo!()
    }

    fn infer_cast_expr_type(&mut self, expr: &PsiNode<RsCastExpr>) -> Ty {
        todo!()
    }

    fn infer_call_expr_type(&mut self, expr: &PsiNode<RsCallExpr>, expected: Expectation) -> Ty {
        todo!()
    }

    /// Unifies the output type with the expected type early, for more coercions and forward
    /// type information on the input expressions.
    fn expected_inputs_for_expected_output(
        &self,
        expected_ret: &Expectation,
        formal_ret: &Ty,
        formal_args: &[Ty],
    ) -> Vec<Ty> {
        todo!()
    }

    fn infer_method_call_expr_type(
        &mut self,
        receiver: Ty,
        method_call: &PsiNode<RsMethodCall>,
        expected: Expectation,
    ) -> Ty {
        todo!()
    }

    fn filter_assoc_items<T: AssocCallee>(
        &self,
        variants: Vec<T>,
        context: &AnyRsElement,
    ) -> Vec<T> {
        todo!()
    }

    fn pick_single_method(
        &self,
        receiver: &Ty,
        variants: Vec<MethodResolveVariant>,
        method_call: &PsiNode<RsMethodCall>,
    ) -> Option<MethodPick> {
        todo!()
    }

    fn unknown_ty_function(arity: usize) -> TyFunctionPointer {
        todo!()
    }

    fn infer_argument_types(
        &mut self,
        formal_input_tys: &[Ty],
        expected_input_tys: &[Ty],
        arg_exprs: &[PsiNode<RsExpr>],
    ) {
        todo!()
    }

    pub fn infer_const_argument_types(
        &mut self,
        const_parameters: &[PsiNode<RsConstParameter>],
        const_arguments: &[AnyRsElement],
    ) {
        todo!()
    }

    fn infer_field_expr_type(&mut self, receiver: Ty, field_lookup: &PsiNode<RsFieldLookup>) -> Ty {
        todo!()
    }

    fn infer_dot_expr_type(&mut self, expr: &PsiNode<RsDotExpr>, expected: Expectation) -> Ty {
        todo!()
    }

    fn infer_loop_expr_type(&mut self, expr: &PsiNode<RsLoopExpr>) -> Ty {
        todo!()
    }

    fn infer_labeled_expr_type(
        &mut self,
        expr: &AnyRsLabeledExpression,
        base_type: Ty,
        match_only_by_label: bool,
    ) -> Ty {
        todo!()
    }

    fn infer_for_expr_type(&mut self, expr: &PsiNode<RsForExpr>) -> Ty {
        todo!()
    }

    fn infer_while_expr_type(&mut self, expr: &PsiNode<RsWhileExpr>) -> Ty {
        todo!()
    }

    fn infer_match_expr_type(&mut self, expr: &PsiNode<RsMatchExpr>, expected: Expectation) -> Ty {
        todo!()
    }

    fn infer_unary_expr_type(&mut self, expr: &PsiNode<RsUnaryExpr>, expected: Expectation) -> Ty {
        todo!()
    }

    fn infer_prefix_inc_expr_type(
        &mut self,
        expr: &PsiNode<RsPrefixIncExpr>,
        expected: Expectation,
    ) -> Ty {
        todo!()
    }

    fn infer_postfix_inc_expr_type(
        &mut self,
        expr: &PsiNode<RsPostfixIncExpr>,
        expected: Expectation,
    ) -> Ty {
        todo!()
    }

    fn infer_postfix_dec_expr_type(
        &mut self,
        expr: &PsiNode<RsPostfixDecExpr>,
        expected: Expectation,
    ) -> Ty {
        todo!()
    }

    fn infer_deref_expr_type(
        &mut self,
        expr: &PsiNode<RsUnaryExpr>,
        operand_expr: &PsiNode<RsExpr>,
    ) -> Ty {
        todo!()
    }

    fn infer_ref_type(
        &mut self,
        expr: &PsiNode<RsExpr>,
        expected: Expectation,
        mutable: Mutability,
        kind: BorrowKind,
    ) -> Ty {
        todo!()
    }

    fn infer_if_expr_type(&mut self, expr: &PsiNode<RsIfExpr>, expected: Expectation) -> Ty {
        todo!()
    }

    fn infer_binary_expr_type(&mut self, expr: &PsiNode<RsBinaryExpr>) -> Ty {
        todo!()
    }

    /// `op` is an overloadable operator.
    fn enforce_overloaded_binop_types(&self, lhs_type: &Ty, rhs_type: &Ty, op: BinaryOperator) {
        todo!()
    }

    /// `op` is an overloadable operator.
    fn select_overloaded_op(
        &self,
        lhs_type: &Ty,
        rhs_type: &Ty,
        op: BinaryOperator,
    ) -> Option<Obligation> {
        todo!()
    }

    fn is_builtin_binop(&self, lhs_type: &Ty, rhs_type: &Ty, op: BinaryOperator) -> bool {
        todo!()
    }

    fn enforce_builtin_binop_types(&self, lhs_type: &Ty, rhs_type: &Ty, op: BinaryOperator) -> Ty {
        todo!()
    }

    fn infer_try_expr_type(&mut self, expr: &PsiNode<RsTryExpr>) -> Ty {
        todo!()
    }

    fn infer_range_type(&mut self, expr: &PsiNode<RsRangeExpr>) -> Ty {
        todo!()
    }

    fn infer_index_expr_type(&mut self, expr: &PsiNode<RsIndexExpr>) -> Ty {
        todo!()
    }

    fn infer_macro_expr_type(
        &mut self,
        macro_expr: &PsiNode<RsMacroExpr>,
        expected: Expectation,
    ) -> Ty {
        todo!()
    }

    fn infer_include_macro(&self, macro_call: &PsiNode<RsMacroCall>) -> Ty {
        todo!()
    }

    fn infer_macro_as_expr(
        &mut self,
        macro_call: &PsiNode<RsMacroCall>,
        expected: Expectation,
    ) -> Ty {
        todo!()
    }

    fn infer_format_macro(
        &mut self,
        macro_call: &PsiNode<RsMacroCall>,
        expected: Expectation,
    ) -> Ty {
        todo!()
    }

    fn infer_child_exprs_recursively(&mut self, psi: &PsiNode<RsNode>) {
        todo!()
    }

    fn infer_lambda_expr_type(
        &mut self,
        expr: &PsiNode<RsLambdaExpr>,
        expected: Expectation,
    ) -> Ty {
        todo!()
    }

    /// The function type (`TyFunctionDef`, `TyFunctionPointer` or `TyClosure`) a lambda is
    /// expected to have.
    fn deduce_lambda_type(&self, expected: &Ty) -> Option<Ty> {
        todo!()
    }

    fn infer_array_type(&mut self, expr: &PsiNode<RsArrayExpr>, expected: Expectation) -> Ty {
        todo!()
    }

    fn infer_yield_expr_type(&mut self, expr: &PsiNode<RsYieldExpr>) -> Ty {
        todo!()
    }

    fn infer_ret_expr_type(&mut self, expr: &PsiNode<RsRetExpr>) -> Ty {
        todo!()
    }

    fn infer_break_expr_type(&mut self, expr: &PsiNode<RsBreakExpr>) -> Ty {
        todo!()
    }

    fn infer_let_expr_type(&mut self, let_expr: &PsiNode<RsLetExpr>) -> Ty {
        todo!()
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
        todo!()
    }

    fn register_try_projection(&self, result_ty: Ty, assoc_type_ty: Ty) {
        todo!()
    }

    fn register<T>(&self, ty: TyWithObligations<T>) -> T {
        self.ctx.fulfill.register(self.ctx, ty)
    }

    pub fn extract_parameter_bindings(&mut self, fn_: &PsiNode<RsFunction>) {
        todo!()
    }

    fn extract_pat_bindings(&mut self, pat: &PsiNode<RsPat>, ty: Ty) {
        todo!()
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
    fn element(&self) -> AnyRsElement;

    fn self_ty(&self) -> &Ty;

    fn source(&self) -> &TraitImplSource;
}

impl AssocCallee for AssocItemScopeEntry {
    fn element(&self) -> AnyRsElement {
        AnyRsElement::from(self.element.clone())
    }

    fn self_ty(&self) -> &Ty {
        &self.self_ty
    }

    fn source(&self) -> &TraitImplSource {
        &self.source
    }
}

impl AssocCallee for MethodResolveVariant {
    fn element(&self) -> AnyRsElement {
        AnyRsElement::from(self.element.clone())
    }

    fn self_ty(&self) -> &Ty {
        &self.self_ty
    }

    fn source(&self) -> &TraitImplSource {
        &self.source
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
        todo!()
    }

    fn type_(&self, db: &RoverDb) -> TyFunctionDef {
        todo!()
    }
}

pub trait TypeInferenceWalkerRsSelfParameterExt {
    /// The type of `self` inside the function.
    fn type_of_value(&self, db: &RoverDb) -> Ty;
}

impl TypeInferenceWalkerRsSelfParameterExt for PsiNode<RsSelfParameter> {
    fn type_of_value(&self, db: &RoverDb) -> Ty {
        todo!()
    }
}

fn self_parameter_type_of_value(
    db: &RoverDb,
    self_parameter: &PsiNode<RsSelfParameter>,
    self_type: &Ty,
) -> Ty {
    todo!()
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
        todo!()
    }
}

fn find_vec_for_element_ty(db: &RoverDb, items: &KnownItems, element_ty: Ty) -> Ty {
    todo!()
}

fn find_option_for_element_ty(db: &RoverDb, items: &KnownItems, element_ty: Ty) -> Ty {
    todo!()
}

fn find_range_ty(db: &RoverDb, items: &KnownItems, range_name: &str, index_type: Option<Ty>) -> Ty {
    todo!()
}

fn make_box(db: &RoverDb, items: &KnownItems, inner_ty: Ty) -> Ty {
    todo!()
}

/// The declared type of `item` with the type parameter `type_param_name` replaced by
/// `inner_ty` and other type parameters replaced by their defaults.
fn make_ty(
    db: &RoverDb,
    item: Option<AnyRsStructOrEnumItemElement>,
    type_param_name: &str,
    inner_ty: Ty,
) -> Ty {
    todo!()
}

fn make_generator(db: &RoverDb, items: &KnownItems, yield_ty: Ty, return_ty: Ty) -> Ty {
    todo!()
}

pub fn is_builtin_index(base_type: &Ty, index_type: &Ty) -> bool {
    matches!(base_type.kind(), TyKind::Array(_) | TyKind::Slice(_))
        && matches!(index_type.kind(), TyKind::Integer(TyInteger::USize, _))
}
