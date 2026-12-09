//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/utils/evaluation/ConstExprEvaluator.kt

use std::ops::RangeInclusive;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsPathType};

use crate::psi::element::{AnyRsElement, PsiElement, PsiNode, RsElement};
use crate::psi::ext::{RsConstantExt, RsReferenceElement};
use crate::resolve::ref_::RsReference;
use crate::types::consts::const_::{
    ArithmeticOp, BinaryOperator, BoolOp, Const, ConstExpr, ConstExprValue, ConstKind,
    CtConstParameter, LogicOp, UnaryOperator,
};
use crate::types::extensions::ExtensionsRsTypeReferenceExt;
use crate::types::infer::FoldExt;
use crate::types::ty::{Ty, TyInteger, TyKind, TypeFoldable, TypeFolder};
use crate::utils::evaluation::{ConstExprBuilderExt, PathExprResolver};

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
        self.to_const_expr(db, expected_ty, resolver)
            .map(|expr| evaluate_expr(expr).to_const())
            .unwrap_or_else(Const::unknown)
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
        let psi = self.psi();
        if let Some(expr) = psi.cast::<RsExpr>() {
            return expr.evaluate(db, expected_ty, resolver);
        }
        let Some(path_type) = psi.cast::<RsPathType>() else {
            return Const::unknown();
        };
        let resolved = path_type
            .path(db)
            .and_then(|path| path.reference(db))
            .and_then(|reference| reference.resolve(db));
        match resolved {
            Some(AnyRsElement::ConstParameter(parameter)) => {
                Const::from(CtConstParameter::new(db, &parameter))
            }
            Some(AnyRsElement::Constant(constant)) if constant.is_const(db) => {
                let ty = constant
                    .type_reference(db)
                    .map_or_else(Ty::unknown, |it| it.norm_type(db));
                constant
                    .expr(db)
                    .map_or_else(Const::unknown, |expr| expr.evaluate(db, &ty, resolver))
            }
            _ => Const::unknown(),
        }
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
        if ty.needs_eval() {
            ty.super_fold_with(self)
        } else {
            ty
        }
    }

    fn fold_const(&mut self, const_: Const) -> Const {
        match const_.kind() {
            ConstKind::Unevaluated(unevaluated) if const_.needs_eval() => {
                evaluate_expr(unevaluated.expr.clone()).to_const()
            }
            _ => const_,
        }
    }
}

/// Simplifies `expr` according to its expected type.
fn evaluate_expr(expr: ConstExpr) -> ConstExpr {
    match expr.expected_ty().as_ref().map(Ty::kind) {
        Some(TyKind::Bool(_)) => simplify_to_bool(expr),
        Some(TyKind::Integer(..)) => simplify_to_integer(expr),
        _ => expr,
    }
}

fn is_bool(expr: &ConstExpr, expected: bool) -> bool {
    matches!(expr, ConstExpr::Value(ConstExprValue::Bool(value)) if *value == expected)
}

fn as_bool(expr: &ConstExpr) -> Option<bool> {
    match expr {
        ConstExpr::Value(ConstExprValue::Bool(value)) => Some(*value),
        _ => None,
    }
}

fn simplify_to_bool(expr: ConstExpr) -> ConstExpr {
    let value = match expr {
        ConstExpr::Constant { ref const_, .. } => match const_.as_bool() {
            Some(value) => value,
            None => return expr,
        },
        ConstExpr::Unary {
            operator,
            expr: inner,
            expected_ty,
        } => {
            if operator != UnaryOperator::Not {
                return ConstExpr::Error;
            }
            match simplify_to_bool(*inner) {
                ConstExpr::Value(ConstExprValue::Bool(value)) => !value,
                ConstExpr::Error => return ConstExpr::Error,
                result => {
                    return ConstExpr::Unary {
                        operator,
                        expr: Box::new(result),
                        expected_ty,
                    };
                }
            }
        }
        ConstExpr::Binary {
            left,
            operator,
            right,
            expected_ty,
        } => {
            let left = simplify_to_bool(*left);
            let right = simplify_to_bool(*right);
            let simplified = |left, right| ConstExpr::Binary {
                left: Box::new(left),
                operator,
                right: Box::new(right),
                expected_ty: expected_ty.clone(),
            };
            let has_error = matches!(left, ConstExpr::Error) || matches!(right, ConstExpr::Error);
            match operator {
                BinaryOperator::Bool(BoolOp::Logic(LogicOp::And)) => {
                    if is_bool(&left, false) || is_bool(&right, false) {
                        false
                    } else if let (Some(left), Some(right)) = (as_bool(&left), as_bool(&right)) {
                        left && right
                    } else if has_error {
                        return ConstExpr::Error;
                    } else {
                        return simplified(left, right);
                    }
                }
                BinaryOperator::Bool(BoolOp::Logic(LogicOp::Or)) => {
                    if is_bool(&left, true) || is_bool(&right, true) {
                        true
                    } else if let (Some(left), Some(right)) = (as_bool(&left), as_bool(&right)) {
                        left || right
                    } else if has_error {
                        return ConstExpr::Error;
                    } else {
                        return simplified(left, right);
                    }
                }
                BinaryOperator::Arithmetic(ArithmeticOp::BitXor) => {
                    if let (Some(left), Some(right)) = (as_bool(&left), as_bool(&right)) {
                        left ^ right
                    } else if has_error {
                        return ConstExpr::Error;
                    } else {
                        return simplified(left, right);
                    }
                }
                _ => return ConstExpr::Error,
            }
        }
        _ => return expr,
    };
    ConstExpr::Value(ConstExprValue::Bool(value))
}

fn as_integer(expr: &ConstExpr) -> Option<i64> {
    match expr {
        ConstExpr::Value(ConstExprValue::Integer { value, .. }) => Some(*value),
        _ => None,
    }
}

fn simplify_to_integer(expr: ConstExpr) -> ConstExpr {
    let Some(expected_ty) = expr.expected_ty() else {
        return ConstExpr::Error;
    };
    let TyKind::Integer(integer_ty, _) = expected_ty.kind() else {
        return ConstExpr::Error;
    };
    let integer_ty = *integer_ty;

    let value = match expr {
        ConstExpr::Constant { ref const_, .. } => match const_.as_long() {
            Some(value) => Some(value),
            None => return expr,
        },
        ConstExpr::Unary {
            operator,
            expr: inner,
            expected_ty,
        } => {
            if operator != UnaryOperator::Minus {
                return ConstExpr::Error;
            }
            match simplify_to_integer(*inner) {
                ConstExpr::Value(ConstExprValue::Integer { value, .. }) => {
                    Some(value.wrapping_neg())
                }
                ConstExpr::Error => return ConstExpr::Error,
                result => {
                    return ConstExpr::Unary {
                        operator,
                        expr: Box::new(result),
                        expected_ty,
                    };
                }
            }
        }
        ConstExpr::Binary {
            left,
            operator,
            right,
            expected_ty,
        } => {
            let left = simplify_to_integer(*left);
            let right = simplify_to_integer(*right);
            if let (Some(left), Some(right)) = (as_integer(&left), as_integer(&right)) {
                let BinaryOperator::Arithmetic(operator) = operator else {
                    return ConstExpr::Error;
                };
                match operator {
                    ArithmeticOp::Add => Some(left.wrapping_add(right)),
                    ArithmeticOp::Sub => Some(left.wrapping_sub(right)),
                    ArithmeticOp::Mul => Some(left.wrapping_mul(right)),
                    ArithmeticOp::Div => (right != 0).then(|| left.wrapping_div(right)),
                    ArithmeticOp::Rem => (right != 0).then(|| left.wrapping_rem(right)),
                    ArithmeticOp::BitAnd => Some(left & right),
                    ArithmeticOp::BitOr => Some(left | right),
                    ArithmeticOp::BitXor => Some(left ^ right),
                    ArithmeticOp::Shl => {
                        (right < i64::BITS as i64 / 8).then(|| left.wrapping_shl(right as u32))
                    }
                    ArithmeticOp::Shr => Some(if right >= i64::BITS as i64 / 8 {
                        0
                    } else {
                        left.wrapping_shr(right as u32)
                    }),
                }
            } else if matches!(left, ConstExpr::Error) || matches!(right, ConstExpr::Error) {
                return ConstExpr::Error;
            } else {
                return ConstExpr::Binary {
                    left: Box::new(left),
                    operator,
                    right: Box::new(right),
                    expected_ty,
                };
            }
        }
        _ => return expr,
    };
    match value.and_then(|value| valid_value_or_none(value, integer_ty)) {
        Some(value) => ConstExpr::Value(ConstExprValue::Integer {
            value,
            expected_ty,
        }),
        None => ConstExpr::Error,
    }
}

fn valid_value_or_none(value: i64, ty: TyInteger) -> Option<i64> {
    ty.valid_values_range().contains(&value).then_some(value)
}
