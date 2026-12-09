//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/utils/evaluation/ConstExprBuilder.kt

use std::sync::LazyLock;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsConstParameter, RsExpr, RsLitExpr};

use crate::psi::element::PsiNode;
use crate::types::consts::const_::{Const, ConstExpr, ConstExprValue, CtConstParameter};
use crate::types::ty::{Mutability, Ty, TyKind, TyReference};
use crate::utils::evaluation::PathExprResolver;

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
        todo!()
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
    todo!()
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
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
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
