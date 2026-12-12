//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/thir/ThirExpr.kt

use rover_syntax::generated::nodes::{RsBlockExpr, RsConstant, RsLitExpr};

use crate::mir::schemas::{MirArm, MirBorrowKind, MirSpan};
use crate::psi::element::PsiNode;
use crate::psi::ext::{BinaryOperator, LogicOp, UnaryOperator};
use crate::thir::{LocalVar, ThirBlock, ThirPat};
use crate::types::consts::const_::Const;
use crate::types::regions::Scope;
use crate::types::ty::{AnyRsStructOrEnumItemElement, Ty};

pub type MirFieldIndex = usize;
pub type MirVariantIndex = usize;

// https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_middle/src/thir.rs#L257
#[derive(Debug, Clone)]
pub struct ThirExpr {
    pub ty: Ty,
    pub span: MirSpan,
    /// The lifetime of this expression if it should be spilled into a temporary.
    /// Should be `None` only if in a constant context.
    pub temp_lifetime: Option<Scope>,
    pub kind: ThirExprKind,
}

impl ThirExpr {
    pub fn new(kind: ThirExprKind, ty: Ty, span: MirSpan) -> ThirExpr {
        ThirExpr {
            ty,
            span,
            temp_lifetime: None,
            kind,
        }
    }

    pub fn with_lifetime(mut self, temp_lifetime: Option<Scope>) -> ThirExpr {
        self.temp_lifetime = temp_lifetime;
        self
    }
}

#[derive(Debug, Clone)]
pub enum ThirExprKind {
    Scope {
        region_scope: Scope,
        expr: Box<ThirExpr>,
    },
    Literal {
        literal: PsiNode<RsLitExpr>,
        neg: bool,
    },
    /// For literals that don't correspond to anything in the HIR.
    NonHirLiteral,
    /// A literal of a ZST type.
    ZstLiteral,
    /// Associated constants and named constants.
    NamedConst {
        def: PsiNode<RsConstant>,
    },
    ConstParam,
    /// A literal containing the address of a `static`.
    /// This is only distinguished from `Literal` so that we can register some info for diagnostics.
    StaticRef,
    Unary {
        op: UnaryOperator,
        arg: Box<ThirExpr>,
    },
    Binary {
        op: BinaryOperator,
        left: Box<ThirExpr>,
        right: Box<ThirExpr>,
    },
    Logical {
        op: LogicOp,
        left: Box<ThirExpr>,
        right: Box<ThirExpr>,
    },
    Block {
        block: Box<ThirBlock>,
    },
    If {
        if_then_scope: Scope,
        cond: Box<ThirExpr>,
        then: Box<ThirExpr>,
        else_: Option<Box<ThirExpr>>,
    },
    Array {
        fields: Vec<ThirExpr>,
    },
    Repeat {
        value: Box<ThirExpr>,
        count: Const,
    },
    Tuple {
        fields: Vec<ThirExpr>,
    },
    /// Access to a field of a struct, a tuple, an union, or an enum.
    Field {
        expr: Box<ThirExpr>,
        /// This can be a named (`.foo`) or unnamed (`.0`) field.
        field_index: MirFieldIndex,
    },
    Loop {
        body: Box<ThirExpr>,
    },
    NeverToAny {
        span_expr: Box<ThirExpr>,
    },
    Break {
        label: Scope,
        expr: Option<Box<ThirExpr>>,
    },
    Continue {
        label: Scope,
    },
    Return {
        value: Option<Box<ThirExpr>>,
    },
    VarRef {
        local: LocalVar,
    },
    /// Used to represent upvars mentioned in a closure/generator.
    UpvarRef,
    /// An assignment `left = right`, which destructures `right` if `left` is not a place.
    Assign {
        left: Box<ThirAssignee>,
        right: Box<ThirExpr>,
    },
    /// A non-overloaded operation assignment, e.g. `lhs += rhs`.
    AssignOp {
        op: BinaryOperator,
        left: Box<ThirExpr>,
        right: Box<ThirExpr>,
    },
    Adt {
        definition: AnyRsStructOrEnumItemElement,
        /// Zero for structs/unions.
        variant_index: MirVariantIndex,
        fields: Vec<FieldExpr>,
        base: Option<Box<FruInfo>>,
    },
    Borrow {
        kind: MirBorrowKind,
        arg: Box<ThirExpr>,
    },
    /// A `&raw [const|mut] $place_expr` raw borrow resulting in type `*[const|mut] T`.
    AddressOf,
    /// A `box <value>` expression.
    Box,
    /// A function call. Method calls and overloaded operators are converted to plain function
    /// calls.
    Call {
        fn_ty: Ty,
        callee: Box<ThirExpr>,
        args: Vec<ThirExpr>,
        from_call: bool,
    },
    /// A *non-overloaded* dereference.
    Deref {
        arg: Box<ThirExpr>,
    },
    /// A cast: `<source> as <type>`. The type we cast to is the type of the parent expression.
    Cast {
        source: Box<ThirExpr>,
    },
    Use {
        source: Box<ThirExpr>,
    },
    Pointer,
    Let {
        pat: ThirPat,
        expr: Box<ThirExpr>,
    },
    Match {
        expr: Box<ThirExpr>,
        arms: Vec<MirArm>,
    },
    /// A *non-overloaded* indexing operation.
    Index {
        lhs: Box<ThirExpr>,
        index: Box<ThirExpr>,
    },
    /// An inline `const` block, e.g. `const {}`.
    ConstBlock {
        block: PsiNode<RsBlockExpr>,
    },
    /// A type ascription on a place.
    PlaceTypeAscription,
    /// A type ascription on a value, e.g. `42: i32`.
    ValueTypeAscription,
    Closure,
    /// Inline assembly, i.e. `asm!()`.
    InlineAsm,
    /// Field offset (`offset_of!`).
    OffsetOf,
    /// An expression taking a reference to a thread local.
    ThreadLocalRef,
    Yield,
}

/// Represents the association of a field identifier and an expression. This is used in struct
/// constructors.
#[derive(Debug, Clone)]
pub struct FieldExpr {
    pub name: MirFieldIndex,
    pub expr: ThirExpr,
}

/// `Foo { ..base }`
#[derive(Debug, Clone)]
pub struct FruInfo {
    pub base: ThirExpr,
    pub field_types: Vec<Ty>,
}

/// The left-hand side of an assignment: a place, or a pattern-like expression of a destructuring
/// assignment such as `(a, b)`, `S { x, y: _ }` or `[first, .., last]`.
#[derive(Debug, Clone)]
pub enum ThirAssignee {
    /// `_`: the value is not assigned anywhere.
    Wild,
    Place(Box<ThirExpr>),
    /// A tuple, a struct or an array, whose parts are assigned to the corresponding assignees.
    Destructure(Vec<ThirAssigneePart>),
}

#[derive(Debug, Clone)]
pub struct ThirAssigneePart {
    pub projection: ThirAssigneeProjection,
    /// The type of the destructured part.
    pub ty: Ty,
    pub assignee: ThirAssignee,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThirAssigneeProjection {
    Field(MirFieldIndex),
    /// An element of an array, counted from its end if `from_end` is set.
    ConstantIndex {
        offset: i64,
        min_length: i64,
        from_end: bool,
    },
}
