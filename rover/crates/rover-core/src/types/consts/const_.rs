//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/consts/Const.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/consts/CtValue.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/consts/CtConstParameter.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/consts/CtInfer.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/consts/CtUnevaluated.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/consts/CtUnknown.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/utils/evaluation/ConstExpr.kt
//!
//! Constants in the type system (array lengths and const generic arguments) and the constant
//! expressions they are evaluated from. Like [`Ty`], a [`Const`] is an immutable,
//! reference-counted value with precomputed flags and hash.

use std::fmt;
use std::hash::{BuildHasher, Hash, Hasher};
use std::sync::LazyLock;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsConstParameter;
use rustc_hash::FxBuildHasher;
use triomphe::Arc;

use crate::psi::completion_utils::original_or_self;
use crate::psi::element::PsiNode;
use crate::types::ty::ty::{
    Kind, Ty, TypeFlags, TypeFoldable, TypeFolder, TypeVisitable, TypeVisitor, next_infer_var_id,
};

#[derive(Clone)]
pub struct Const(Arc<ConstData>);

pub struct ConstData {
    pub kind: ConstKind,
    pub flags: TypeFlags,
    hash: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ConstKind {
    Value(CtValue),
    ConstParameter(CtConstParameter),
    InferVar(CtInferVar),
    /// Used for caching only.
    FreshInferVar(FreshCtInferVar),
    Unevaluated(CtUnevaluated),
    Unknown,
}

impl ConstKind {
    fn compute_flags(&self) -> TypeFlags {
        match self {
            ConstKind::Value(_) | ConstKind::FreshInferVar(_) | ConstKind::Unknown => {
                TypeFlags::empty()
            }
            ConstKind::ConstParameter(_) => TypeFlags::HAS_CT_PARAMETER,
            ConstKind::InferVar(_) => TypeFlags::HAS_CT_INFER,
            ConstKind::Unevaluated(it) => TypeFlags::HAS_CT_UNEVALUATED | it.expr.flags(),
        }
    }
}

impl Const {
    pub fn new(kind: ConstKind) -> Const {
        let flags = kind.compute_flags();
        let hash = FxBuildHasher.hash_one(&kind);
        Const(Arc::new(ConstData { kind, flags, hash }))
    }

    pub fn unknown() -> Const {
        static UNKNOWN: LazyLock<Const> = LazyLock::new(|| Const::new(ConstKind::Unknown));
        UNKNOWN.clone()
    }

    pub fn kind(&self) -> &ConstKind {
        &self.0.kind
    }

    pub fn data(&self) -> &ConstData {
        &self.0
    }

    pub fn flags(&self) -> TypeFlags {
        self.0.flags
    }

    pub fn ptr_eq(&self, other: &Const) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn is_unknown(&self) -> bool {
        matches!(self.kind(), ConstKind::Unknown)
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self.kind() {
            ConstKind::Value(CtValue {
                expr: ConstExprValue::Bool(value),
            }) => Some(*value),
            _ => None,
        }
    }

    pub fn as_long(&self) -> Option<i64> {
        match self.kind() {
            ConstKind::Value(CtValue {
                expr: ConstExprValue::Integer { value, .. },
            }) => Some(*value),
            _ => None,
        }
    }
}

impl PartialEq for Const {
    fn eq(&self, other: &Const) -> bool {
        self.ptr_eq(other) || (self.0.hash == other.0.hash && self.0.kind == other.0.kind)
    }
}

impl Eq for Const {}

impl Hash for Const {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.0.hash);
    }
}

impl fmt::Debug for Const {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.kind().fmt(f)
    }
}

impl Kind for Const {
    fn flags(&self) -> TypeFlags {
        self.0.flags
    }
}

impl TypeVisitable for Const {
    fn visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        visitor.visit_const(self)
    }

    fn super_visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        match self.kind() {
            ConstKind::Unevaluated(it) => it.expr.visit_with(visitor),
            _ => false,
        }
    }
}

impl TypeFoldable for Const {
    fn fold_with<F: TypeFolder>(&self, folder: &mut F) -> Const {
        folder.fold_const(self.clone())
    }

    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> Const {
        match self.kind() {
            ConstKind::Unevaluated(it) => Const::from(CtUnevaluated {
                expr: it.expr.fold_with(folder),
            }),
            _ => self.clone(),
        }
    }
}

macro_rules! const_from_kind {
    ($($payload:ident => $variant:ident,)+) => {
        $(
            impl From<$payload> for Const {
                fn from(it: $payload) -> Const {
                    Const::new(ConstKind::$variant(it))
                }
            }
        )+
    };
}

const_from_kind! {
    CtValue => Value,
    CtConstParameter => ConstParameter,
    CtInferVar => InferVar,
    FreshCtInferVar => FreshInferVar,
    CtUnevaluated => Unevaluated,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CtValue {
    pub expr: ConstExprValue,
}

impl fmt::Display for CtValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.expr.fmt(f)
    }
}

/// A const generic parameter, e.g. `N` in `struct S<const N: usize>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CtConstParameter {
    pub parameter: PsiNode<RsConstParameter>,
}

impl CtConstParameter {
    /// The same parameters from original and copy files (in completion) are treated as equal.
    pub fn new(db: &RoverDb, parameter: &PsiNode<RsConstParameter>) -> CtConstParameter {
        CtConstParameter {
            parameter: original_or_self(db, parameter),
        }
    }
}

/// A constant inference variable. Variables are compared by identity, see
/// [`crate::types::ty::ty::TyVar`].
#[derive(Debug, Clone)]
pub struct CtInferVar {
    pub id: u64,
    pub origin: Option<Const>,
}

impl CtInferVar {
    pub fn new(origin: Option<Const>) -> CtInferVar {
        CtInferVar {
            id: next_infer_var_id(),
            origin,
        }
    }
}

impl PartialEq for CtInferVar {
    fn eq(&self, other: &CtInferVar) -> bool {
        self.id == other.id
    }
}

impl Eq for CtInferVar {}

impl Hash for CtInferVar {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FreshCtInferVar {
    pub id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CtUnevaluated {
    pub expr: ConstExpr,
}

impl fmt::Display for CtUnevaluated {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<unknown>")
    }
}

/// A constant expression, built from the PSI of a constant and evaluated into a [`Const`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ConstExpr {
    Unary {
        operator: UnaryOperator,
        expr: Box<ConstExpr>,
        expected_ty: Ty,
    },
    Binary {
        left: Box<ConstExpr>,
        operator: BinaryOperator,
        right: Box<ConstExpr>,
        expected_ty: Ty,
    },
    Constant {
        const_: Const,
        expected_ty: Ty,
    },
    Value(ConstExprValue),
    Error,
}

impl ConstExpr {
    pub fn flags(&self) -> TypeFlags {
        match self {
            ConstExpr::Unary { expr, .. } => expr.flags(),
            ConstExpr::Binary { left, right, .. } => left.flags() | right.flags(),
            ConstExpr::Constant { const_, .. } => const_.flags(),
            ConstExpr::Value(_) | ConstExpr::Error => TypeFlags::empty(),
        }
    }

    pub fn expected_ty(&self) -> Option<Ty> {
        match self {
            ConstExpr::Unary { expected_ty, .. }
            | ConstExpr::Binary { expected_ty, .. }
            | ConstExpr::Constant { expected_ty, .. } => Some(expected_ty.clone()),
            ConstExpr::Value(value) => Some(value.expected_ty()),
            ConstExpr::Error => None,
        }
    }

    pub fn to_const(&self) -> Const {
        match self {
            ConstExpr::Constant { const_, .. } => const_.clone(),
            ConstExpr::Value(value) => Const::from(CtValue {
                expr: value.clone(),
            }),
            ConstExpr::Error => Const::unknown(),
            ConstExpr::Unary { .. } | ConstExpr::Binary { .. } => {
                Const::from(CtUnevaluated { expr: self.clone() })
            }
        }
    }
}

impl TypeVisitable for ConstExpr {
    fn super_visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        match self {
            ConstExpr::Unary { expr, .. } => expr.visit_with(visitor),
            ConstExpr::Binary { left, right, .. } => {
                left.visit_with(visitor) || right.visit_with(visitor)
            }
            ConstExpr::Constant { const_, .. } => const_.visit_with(visitor),
            ConstExpr::Value(_) | ConstExpr::Error => false,
        }
    }
}

impl TypeFoldable for ConstExpr {
    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> ConstExpr {
        match self {
            ConstExpr::Unary {
                operator,
                expr,
                expected_ty,
            } => ConstExpr::Unary {
                operator: *operator,
                expr: expr.fold_with(folder),
                expected_ty: expected_ty.clone(),
            },
            ConstExpr::Binary {
                left,
                operator,
                right,
                expected_ty,
            } => ConstExpr::Binary {
                left: left.fold_with(folder),
                operator: *operator,
                right: right.fold_with(folder),
                expected_ty: expected_ty.clone(),
            },
            ConstExpr::Constant {
                const_,
                expected_ty,
            } => ConstExpr::Constant {
                const_: const_.fold_with(folder),
                expected_ty: expected_ty.clone(),
            },
            ConstExpr::Value(_) | ConstExpr::Error => self.clone(),
        }
    }
}

/// An evaluated constant expression (IntelliJ-Rust `ConstExpr.Value`).
#[derive(Debug, Clone)]
pub enum ConstExprValue {
    Bool(bool),
    Integer {
        value: i64,
        expected_ty: Ty,
    },
    Float {
        value: f64,
        expected_ty: Ty,
    },
    Char(String),
    /// A string literal; `expected_ty` is a reference type.
    Str {
        value: String,
        expected_ty: Ty,
    },
}

impl ConstExprValue {
    pub fn expected_ty(&self) -> Ty {
        match self {
            ConstExprValue::Bool(_) => Ty::bool(),
            ConstExprValue::Char(_) => Ty::char(),
            ConstExprValue::Integer { expected_ty, .. }
            | ConstExprValue::Float { expected_ty, .. }
            | ConstExprValue::Str { expected_ty, .. } => expected_ty.clone(),
        }
    }
}

impl PartialEq for ConstExprValue {
    fn eq(&self, other: &ConstExprValue) -> bool {
        match (self, other) {
            (ConstExprValue::Bool(a), ConstExprValue::Bool(b)) => a == b,
            (
                ConstExprValue::Integer {
                    value: a,
                    expected_ty: a_ty,
                },
                ConstExprValue::Integer {
                    value: b,
                    expected_ty: b_ty,
                },
            ) => a == b && a_ty == b_ty,
            (
                ConstExprValue::Float {
                    value: a,
                    expected_ty: a_ty,
                },
                ConstExprValue::Float {
                    value: b,
                    expected_ty: b_ty,
                },
            ) => a.to_bits() == b.to_bits() && a_ty == b_ty,
            (ConstExprValue::Char(a), ConstExprValue::Char(b)) => a == b,
            (
                ConstExprValue::Str {
                    value: a,
                    expected_ty: a_ty,
                },
                ConstExprValue::Str {
                    value: b,
                    expected_ty: b_ty,
                },
            ) => a == b && a_ty == b_ty,
            _ => false,
        }
    }
}

impl Eq for ConstExprValue {}

impl Hash for ConstExprValue {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            ConstExprValue::Bool(value) => value.hash(state),
            ConstExprValue::Integer { value, expected_ty } => {
                value.hash(state);
                expected_ty.hash(state);
            }
            ConstExprValue::Float { value, expected_ty } => {
                value.to_bits().hash(state);
                expected_ty.hash(state);
            }
            ConstExprValue::Char(value) => value.hash(state),
            ConstExprValue::Str { value, expected_ty } => {
                value.hash(state);
                expected_ty.hash(state);
            }
        }
    }
}

impl fmt::Display for ConstExprValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConstExprValue::Bool(value) => value.fmt(f),
            ConstExprValue::Integer { value, .. } => value.fmt(f),
            ConstExprValue::Float { value, .. } => fmt_double(*value, f),
            ConstExprValue::Char(value) | ConstExprValue::Str { value, .. } => f.write_str(value),
        }
    }
}

/// Formats like the JVM's `Double.toString` for the values constant evaluation produces.
fn fmt_double(value: f64, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    if value.is_nan() {
        f.write_str("NaN")
    } else if value.is_infinite() {
        f.write_str(if value > 0.0 { "Infinity" } else { "-Infinity" })
    } else if value.fract() == 0.0 && value.abs() < 1e7 {
        write!(f, "{value:.1}")
    } else {
        write!(f, "{value}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnaryOperator {
    /// `&a`
    Ref,
    /// `&mut a`
    RefMut,
    /// `*a`
    Deref,
    /// `-a`
    Minus,
    /// `!a`
    Not,
    /// `box a`
    Box,
    /// `&raw const a`
    RawRefConst,
    /// `&raw mut a`
    RawRefMut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BinaryOperator {
    Arithmetic(ArithmeticOp),
    Bool(BoolOp),
    Assignment(AssignmentOp),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArithmeticOp {
    /// `a + b`
    Add,
    /// `a - b`
    Sub,
    /// `a * b`
    Mul,
    /// `a / b`
    Div,
    /// `a % b`
    Rem,
    /// `a & b`
    BitAnd,
    /// `a | b`
    BitOr,
    /// `a ^ b`
    BitXor,
    /// `a << b`
    Shl,
    /// `a >> b`
    Shr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BoolOp {
    Logic(LogicOp),
    Equality(EqualityOp),
    Comparison(ComparisonOp),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LogicOp {
    /// `a && b`
    And,
    /// `a || b`
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EqualityOp {
    /// `a == b`
    Eq,
    /// `a != b`
    Excleq,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ComparisonOp {
    /// `a < b`
    Lt,
    /// `a <= b`
    Lteq,
    /// `a > b`
    Gt,
    /// `a >= b`
    Gteq,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AssignmentOp {
    /// `a = b`
    Eq,
    ArithmeticAssignment(ArithmeticAssignmentOp),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArithmeticAssignmentOp {
    /// `a &= b`
    Andeq,
    /// `a |= b`
    Oreq,
    /// `a += b`
    Pluseq,
    /// `a -= b`
    Minuseq,
    /// `a *= b`
    Muleq,
    /// `a /= b`
    Diveq,
    /// `a %= b`
    Remeq,
    /// `a ^= b`
    Xoreq,
    /// `a >>= b`
    Gtgteq,
    /// `a <<= b`
    Ltlteq,
}

impl From<ArithmeticOp> for BinaryOperator {
    fn from(op: ArithmeticOp) -> BinaryOperator {
        BinaryOperator::Arithmetic(op)
    }
}

impl From<BoolOp> for BinaryOperator {
    fn from(op: BoolOp) -> BinaryOperator {
        BinaryOperator::Bool(op)
    }
}

impl From<LogicOp> for BinaryOperator {
    fn from(op: LogicOp) -> BinaryOperator {
        BinaryOperator::Bool(BoolOp::Logic(op))
    }
}

impl From<EqualityOp> for BinaryOperator {
    fn from(op: EqualityOp) -> BinaryOperator {
        BinaryOperator::Bool(BoolOp::Equality(op))
    }
}

impl From<ComparisonOp> for BinaryOperator {
    fn from(op: ComparisonOp) -> BinaryOperator {
        BinaryOperator::Bool(BoolOp::Comparison(op))
    }
}

impl From<AssignmentOp> for BinaryOperator {
    fn from(op: AssignmentOp) -> BinaryOperator {
        BinaryOperator::Assignment(op)
    }
}

impl From<ArithmeticAssignmentOp> for BinaryOperator {
    fn from(op: ArithmeticAssignmentOp) -> BinaryOperator {
        BinaryOperator::Assignment(AssignmentOp::ArithmeticAssignment(op))
    }
}
