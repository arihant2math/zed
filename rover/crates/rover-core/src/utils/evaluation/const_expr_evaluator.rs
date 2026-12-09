//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/utils/evaluation/ConstExprEvaluator.kt

use std::ops::RangeInclusive;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExpr;

use crate::psi::element::{PsiNode, RsElement};
use crate::types::consts::const_::{Const, ConstExpr};
use crate::types::ty::{Ty, TyInteger, TypeFoldable, TypeFolder};
use crate::utils::evaluation::PathExprResolver;

pub trait ConstExprEvaluatorRsExprExt {
    /// Builds a constant expression of type `expected_ty` from the expression and evaluates it.
    /// Returns an unknown constant if the expression can't be evaluated.
    fn evaluate(
        &self,
        db: &RoverDb,
        expected_ty: &Ty,
        resolver: Option<&PathExprResolver<'_>>,
    ) -> Const;
}

impl ConstExprEvaluatorRsExprExt for PsiNode<RsExpr> {
    fn evaluate(
        &self,
        db: &RoverDb,
        expected_ty: &Ty,
        resolver: Option<&PathExprResolver<'_>>,
    ) -> Const {
        todo!()
    }
}

pub trait ConstExprEvaluatorRsElementExt {
    /// Evaluates a const generic argument: either an expression or a path type referring to a
    /// const parameter or a constant.
    fn to_const(
        &self,
        db: &RoverDb,
        expected_ty: &Ty,
        resolver: Option<&PathExprResolver<'_>>,
    ) -> Const;
}

impl<E: RsElement> ConstExprEvaluatorRsElementExt for E {
    fn to_const(
        &self,
        db: &RoverDb,
        expected_ty: &Ty,
        resolver: Option<&PathExprResolver<'_>>,
    ) -> Const {
        todo!()
    }
}

pub trait ConstExprEvaluatorTypeFoldableExt: TypeFoldable {
    /// Evaluates every unevaluated constant inside `self`.
    fn try_evaluate(&self) -> Self;
}

impl<T: TypeFoldable> ConstExprEvaluatorTypeFoldableExt for T {
    fn try_evaluate(&self) -> T {
        self.fold_with(&mut TryEvaluateFolder)
    }
}

pub trait ConstExprEvaluatorTyIntegerExt {
    /// The values representable by the integer type. Values of types wider than `i64` are
    /// clamped to the `i64` range.
    fn valid_values_range(self) -> RangeInclusive<i64>;
}

impl ConstExprEvaluatorTyIntegerExt for TyInteger {
    fn valid_values_range(self) -> RangeInclusive<i64> {
        match self {
            TyInteger::U8 => 0..=(1 << 8) - 1,
            TyInteger::U16 => 0..=(1 << 16) - 1,
            TyInteger::U32 => 0..=(1 << 32) - 1,
            TyInteger::U64 | TyInteger::U128 | TyInteger::USize => 0..=i64::MAX,
            TyInteger::I8 => -(1 << 7)..=(1 << 7) - 1,
            TyInteger::I16 => -(1 << 15)..=(1 << 15) - 1,
            TyInteger::I32 => -(1 << 31)..=(1 << 31) - 1,
            TyInteger::I64 | TyInteger::I128 | TyInteger::ISize => i64::MIN..=i64::MAX,
        }
    }
}

struct TryEvaluateFolder;

impl TypeFolder for TryEvaluateFolder {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        todo!()
    }

    fn fold_const(&mut self, const_: Const) -> Const {
        todo!()
    }
}

/// Simplifies `expr` according to its expected type.
fn evaluate_expr(expr: ConstExpr) -> ConstExpr {
    todo!()
}

fn simplify_to_bool(expr: ConstExpr) -> ConstExpr {
    todo!()
}

fn simplify_to_integer(expr: ConstExpr) -> ConstExpr {
    todo!()
}

fn valid_value_or_none(value: i64, ty: TyInteger) -> Option<i64> {
    ty.valid_values_range().contains(&value).then_some(value)
}
