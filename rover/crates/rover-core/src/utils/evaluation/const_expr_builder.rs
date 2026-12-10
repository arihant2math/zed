//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/utils/evaluation/ConstExprBuilder.kt

use std::sync::LazyLock;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsBinaryExpr, RsBlockExpr, RsConstParameter, RsConstant, RsExpr, RsLitExpr, RsMacroExpr,
    RsParenExpr, RsPathExpr, RsPathType, RsUnaryExpr,
};

use crate::macros::builtin::evaluate_cfg_macro_call;
use crate::psi::element::PsiNode;
use crate::psi::ext::{
    RsBlockExt, RsConstantExt, RsExprRsBinaryExprExt, RsExprRsUnaryExprExt, RsLitExprExt,
    RsTypeReferenceExt,
};
use crate::types::consts::const_::{
    ArithmeticOp, BinaryOperator, BoolOp, Const, ConstExpr, ConstExprValue, CtConstParameter,
    UnaryOperator,
};
use crate::types::ty::{Mutability, Ty, TyKind, TyPrimitive, TyReference};
use crate::utils::evaluation::{PathExprResolver, ThreeValuedLogic};

pub trait ConstExprBuilderExt {
    /// Builds a constant expression of type `expected_ty` from the expression, or returns
    /// `None` if the expression can't be a constant of that type.
    fn to_const_expr(
        &self,
        db: &RoverDb,
        expected_ty: &Ty,
        resolver: Option<&PathExprResolver<'_>>,
    ) -> Option<ConstExpr>;
}

impl ConstExprBuilderExt for PsiNode<RsExpr> {
    fn to_const_expr(
        &self,
        db: &RoverDb,
        expected_ty: &Ty,
        resolver: Option<&PathExprResolver<'_>>,
    ) -> Option<ConstExpr> {
        let resolver = resolver.cloned();
        match expected_ty.kind() {
            TyKind::Integer(..) => {
                IntegerConstExprBuilder::new(expected_ty.clone(), resolver).build(db, Some(self))
            }
            TyKind::Bool(_) => BoolConstExprBuilder::new(resolver).build(db, Some(self)),
            TyKind::Float(..) => {
                FloatConstExprBuilder::new(expected_ty.clone(), resolver).build(db, Some(self))
            }
            TyKind::Char(_) => CharConstExprBuilder::new(resolver).build(db, Some(self)),
            _ if *expected_ty == *STR_REF_TYPE => {
                StrConstExprBuilder::new(resolver).build(db, Some(self))
            }
            _ => None,
        }
    }
}

static STR_REF_TYPE: LazyLock<Ty> = LazyLock::new(|| {
    Ty::new(TyKind::Reference(TyReference::new(
        Ty::str(),
        Mutability::Immutable,
    )))
});

/// Prevents stack overflows on deeply nested expressions.
const MAX_EXPR_DEPTH: usize = 64;

trait ConstExprBuilder: Sized {
    type Value;

    fn expected_ty(&self) -> &Ty;

    fn resolver(&self) -> Option<&PathExprResolver<'_>>;

    fn value(&self, db: &RoverDb, expr: &PsiNode<RsLitExpr>) -> Option<Self::Value>;

    fn wrap(&self, value: Self::Value) -> ConstExpr;

    fn copy_with_default_resolver(&self) -> Self;

    fn make_leaf_value(&self, db: &RoverDb, expr: &PsiNode<RsLitExpr>) -> Option<ConstExpr> {
        self.value(db, expr).map(|value| self.wrap(value))
    }

    fn make_leaf_parameter(
        &self,
        db: &RoverDb,
        parameter: &PsiNode<RsConstParameter>,
    ) -> ConstExpr {
        ConstExpr::Constant {
            const_: Const::from(CtConstParameter::new(db, parameter)),
            expected_ty: self.expected_ty().clone(),
        }
    }

    fn build(&self, db: &RoverDb, expr: Option<&PsiNode<RsExpr>>) -> Option<ConstExpr> {
        self.build_with_depth(db, expr, 0)
    }

    fn build_with_depth(
        &self,
        db: &RoverDb,
        expr: Option<&PsiNode<RsExpr>>,
        depth: usize,
    ) -> Option<ConstExpr> {
        if depth >= MAX_EXPR_DEPTH {
            return None;
        }
        self.build_inner(db, expr, depth)
    }

    fn build_inner(
        &self,
        db: &RoverDb,
        expr: Option<&PsiNode<RsExpr>>,
        depth: usize,
    ) -> Option<ConstExpr> {
        build_inner_common(self, db, expr, depth)
    }
}

/// Handles the expressions every builder supports: literals, parentheses, blocks and paths
/// to constants and const parameters.
fn build_inner_common<B: ConstExprBuilder>(
    builder: &B,
    db: &RoverDb,
    expr: Option<&PsiNode<RsExpr>>,
    depth: usize,
) -> Option<ConstExpr> {
    let expr = expr?;
    if let Some(lit) = expr.cast::<RsLitExpr>() {
        return builder.make_leaf_value(db, &lit);
    }
    if let Some(paren) = expr.cast::<RsParenExpr>() {
        return builder.build_with_depth(db, paren.expr(db).as_ref(), depth + 1);
    }
    if let Some(block_expr) = expr.cast::<RsBlockExpr>() {
        let tail = block_expr
            .block(db)
            .and_then(|block| block.expanded_tail_expr(db));
        return builder.build_with_depth(db, tail.as_ref(), depth + 1);
    }
    let path_expr = expr.cast::<RsPathExpr>()?;

    let element = builder
        .resolver()
        .and_then(|resolver| resolver.invoke(db, &path_expr));
    let constant = element
        .as_ref()
        .and_then(|it| it.cast::<PsiNode<RsConstant>>());
    let parameter = element
        .as_ref()
        .and_then(|it| it.cast::<PsiNode<RsConstParameter>>());

    let type_reference = match (&constant, &parameter) {
        (Some(constant), _) => constant
            .type_reference(db)
            .filter(|_| constant.is_const(db)),
        (None, Some(parameter)) => parameter.type_reference(db),
        (None, None) => None,
    };

    let path = type_reference?
        .skip_parens(db)
        .cast::<RsPathType>()?
        .path(db)?;
    let primitive = TyPrimitive::from_path(db, &path, true, None)?;
    if primitive.to_ty() != *builder.expected_ty() {
        return None;
    }

    if let Some(constant) = constant {
        builder.copy_with_default_resolver().build_with_depth(
            db,
            constant.expr(db).as_ref(),
            depth + 1,
        )
    } else {
        parameter.map(|parameter| builder.make_leaf_parameter(db, &parameter))
    }
}

struct IntegerConstExprBuilder<'a> {
    expected_ty: Ty,
    resolver: Option<PathExprResolver<'a>>,
}

impl<'a> IntegerConstExprBuilder<'a> {
    fn new(expected_ty: Ty, resolver: Option<PathExprResolver<'a>>) -> IntegerConstExprBuilder<'a> {
        IntegerConstExprBuilder {
            expected_ty,
            resolver,
        }
    }
}

impl ConstExprBuilder for IntegerConstExprBuilder<'_> {
    type Value = i64;

    fn expected_ty(&self) -> &Ty {
        &self.expected_ty
    }

    fn resolver(&self) -> Option<&PathExprResolver<'_>> {
        self.resolver.as_ref()
    }

    fn value(&self, db: &RoverDb, expr: &PsiNode<RsLitExpr>) -> Option<i64> {
        expr.integer_value(db)
    }

    fn wrap(&self, value: i64) -> ConstExpr {
        ConstExpr::Value(ConstExprValue::Integer {
            value,
            expected_ty: self.expected_ty.clone(),
        })
    }

    fn copy_with_default_resolver(&self) -> Self {
        IntegerConstExprBuilder::new(self.expected_ty.clone(), Some(PathExprResolver::default()))
    }

    fn build_inner(
        &self,
        db: &RoverDb,
        expr: Option<&PsiNode<RsExpr>>,
        depth: usize,
    ) -> Option<ConstExpr> {
        let expr = expr?;
        if let Some(unary) = expr.cast::<RsUnaryExpr>() {
            if unary.operator_type(db) != UnaryOperator::Minus {
                return None;
            }
            let value = self.build_with_depth(db, unary.expr(db).as_ref(), depth + 1)?;
            return Some(ConstExpr::Unary {
                operator: UnaryOperator::Minus,
                expr: Box::new(value),
                expected_ty: self.expected_ty.clone(),
            });
        }
        if let Some(binary) = expr.cast::<RsBinaryExpr>() {
            let BinaryOperator::Arithmetic(operator) = binary.operator_type(db) else {
                return None;
            };
            let left = self.build_with_depth(db, binary.left(db).as_ref(), depth + 1)?;
            let right = self.build_with_depth(db, binary.right(db).as_ref(), depth + 1)?;
            return Some(ConstExpr::Binary {
                left: Box::new(left),
                operator: operator.into(),
                right: Box::new(right),
                expected_ty: self.expected_ty.clone(),
            });
        }
        build_inner_common(self, db, Some(expr), depth)
    }
}

struct BoolConstExprBuilder<'a> {
    expected_ty: Ty,
    resolver: Option<PathExprResolver<'a>>,
}

impl<'a> BoolConstExprBuilder<'a> {
    fn new(resolver: Option<PathExprResolver<'a>>) -> BoolConstExprBuilder<'a> {
        BoolConstExprBuilder {
            expected_ty: Ty::bool(),
            resolver,
        }
    }
}

impl ConstExprBuilder for BoolConstExprBuilder<'_> {
    type Value = bool;

    fn expected_ty(&self) -> &Ty {
        &self.expected_ty
    }

    fn resolver(&self) -> Option<&PathExprResolver<'_>> {
        self.resolver.as_ref()
    }

    fn value(&self, db: &RoverDb, expr: &PsiNode<RsLitExpr>) -> Option<bool> {
        expr.boolean_value(db)
    }

    fn wrap(&self, value: bool) -> ConstExpr {
        ConstExpr::Value(ConstExprValue::Bool(value))
    }

    fn copy_with_default_resolver(&self) -> Self {
        BoolConstExprBuilder::new(Some(PathExprResolver::default()))
    }

    fn build_inner(
        &self,
        db: &RoverDb,
        expr: Option<&PsiNode<RsExpr>>,
        depth: usize,
    ) -> Option<ConstExpr> {
        let expr = expr?;
        if let Some(binary) = expr.cast::<RsBinaryExpr>() {
            let operator = binary.operator_type(db);
            return match operator {
                BinaryOperator::Bool(BoolOp::Logic(op)) => {
                    let left = self.build_with_depth(db, binary.left(db).as_ref(), depth + 1)?;
                    let right = self
                        .build_with_depth(db, binary.right(db).as_ref(), depth + 1)
                        .unwrap_or(ConstExpr::Error);
                    Some(ConstExpr::Binary {
                        left: Box::new(left),
                        operator: op.into(),
                        right: Box::new(right),
                        expected_ty: self.expected_ty.clone(),
                    })
                }
                BinaryOperator::Arithmetic(ArithmeticOp::BitXor) => {
                    let left = self.build_with_depth(db, binary.left(db).as_ref(), depth + 1)?;
                    let right = self.build_with_depth(db, binary.right(db).as_ref(), depth + 1)?;
                    Some(ConstExpr::Binary {
                        left: Box::new(left),
                        operator: ArithmeticOp::BitXor.into(),
                        right: Box::new(right),
                        expected_ty: self.expected_ty.clone(),
                    })
                }
                _ => None,
            };
        }
        if let Some(macro_call) = expr
            .cast::<RsMacroExpr>()
            .and_then(|macro_expr| macro_expr.macro_call(db))
        {
            return match evaluate_cfg_macro_call(db, &macro_call) {
                ThreeValuedLogic::True => Some(self.wrap(true)),
                ThreeValuedLogic::False => Some(self.wrap(false)),
                ThreeValuedLogic::Unknown => None,
            };
        }
        if let Some(unary) = expr.cast::<RsUnaryExpr>() {
            if unary.operator_type(db) != UnaryOperator::Not {
                return None;
            }
            let value = self.build_with_depth(db, unary.expr(db).as_ref(), depth + 1)?;
            return Some(ConstExpr::Unary {
                operator: UnaryOperator::Not,
                expr: Box::new(value),
                expected_ty: self.expected_ty.clone(),
            });
        }
        build_inner_common(self, db, Some(expr), depth)
    }
}

struct FloatConstExprBuilder<'a> {
    expected_ty: Ty,
    resolver: Option<PathExprResolver<'a>>,
}

impl<'a> FloatConstExprBuilder<'a> {
    fn new(expected_ty: Ty, resolver: Option<PathExprResolver<'a>>) -> FloatConstExprBuilder<'a> {
        FloatConstExprBuilder {
            expected_ty,
            resolver,
        }
    }
}

impl ConstExprBuilder for FloatConstExprBuilder<'_> {
    type Value = f64;

    fn expected_ty(&self) -> &Ty {
        &self.expected_ty
    }

    fn resolver(&self) -> Option<&PathExprResolver<'_>> {
        self.resolver.as_ref()
    }

    fn value(&self, db: &RoverDb, expr: &PsiNode<RsLitExpr>) -> Option<f64> {
        expr.float_value(db)
    }

    fn wrap(&self, value: f64) -> ConstExpr {
        ConstExpr::Value(ConstExprValue::Float {
            value,
            expected_ty: self.expected_ty.clone(),
        })
    }

    fn copy_with_default_resolver(&self) -> Self {
        FloatConstExprBuilder::new(self.expected_ty.clone(), Some(PathExprResolver::default()))
    }
}

struct CharConstExprBuilder<'a> {
    expected_ty: Ty,
    resolver: Option<PathExprResolver<'a>>,
}

impl<'a> CharConstExprBuilder<'a> {
    fn new(resolver: Option<PathExprResolver<'a>>) -> CharConstExprBuilder<'a> {
        CharConstExprBuilder {
            expected_ty: Ty::char(),
            resolver,
        }
    }
}

impl ConstExprBuilder for CharConstExprBuilder<'_> {
    type Value = String;

    fn expected_ty(&self) -> &Ty {
        &self.expected_ty
    }

    fn resolver(&self) -> Option<&PathExprResolver<'_>> {
        self.resolver.as_ref()
    }

    fn value(&self, db: &RoverDb, expr: &PsiNode<RsLitExpr>) -> Option<String> {
        expr.char_value(db)
    }

    fn wrap(&self, value: String) -> ConstExpr {
        ConstExpr::Value(ConstExprValue::Char(value))
    }

    fn copy_with_default_resolver(&self) -> Self {
        CharConstExprBuilder::new(Some(PathExprResolver::default()))
    }
}

struct StrConstExprBuilder<'a> {
    expected_ty: Ty,
    resolver: Option<PathExprResolver<'a>>,
}

impl<'a> StrConstExprBuilder<'a> {
    fn new(resolver: Option<PathExprResolver<'a>>) -> StrConstExprBuilder<'a> {
        StrConstExprBuilder {
            expected_ty: STR_REF_TYPE.clone(),
            resolver,
        }
    }
}

impl ConstExprBuilder for StrConstExprBuilder<'_> {
    type Value = String;

    fn expected_ty(&self) -> &Ty {
        &self.expected_ty
    }

    fn resolver(&self) -> Option<&PathExprResolver<'_>> {
        self.resolver.as_ref()
    }

    fn value(&self, db: &RoverDb, expr: &PsiNode<RsLitExpr>) -> Option<String> {
        expr.string_value(db)
    }

    fn wrap(&self, value: String) -> ConstExpr {
        ConstExpr::Value(ConstExprValue::Str {
            value,
            expected_ty: self.expected_ty.clone(),
        })
    }

    fn copy_with_default_resolver(&self) -> Self {
        StrConstExprBuilder::new(Some(PathExprResolver::default()))
    }
}
