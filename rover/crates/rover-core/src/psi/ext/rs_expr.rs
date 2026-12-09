//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsExpr.kt

use rover_cargo::util::AutoInjectedCrates;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsArrayExpr, RsArrayType, RsBinaryExpr, RsBinaryOp, RsBlockExpr, RsCastExpr, RsConstant,
    RsDotExpr, RsEnumVariant, RsExpr, RsExprStmt, RsFunction, RsParenExpr, RsStructLiteral,
    RsTraitItem, RsTupleExpr, RsTypeArgumentList, RsUnaryExpr, RsVariantDiscriminant,
};
use rover_syntax::red::SyntaxToken;

use crate::psi::element::{AnyRsItemElement, FromPsiNode, PsiElement, PsiNode};
use crate::psi::ext::{
    PsiElementPsiNodeExt, RsArrayExprExt, RsBinaryOpExt, RsBlockExprExt, RsConstantExt,
    RsFunctionExt, RsStmtRsExprStmtExt, RsUnaryExprExt,
};
use crate::resolve::KnownItems;
pub use crate::types::consts::const_::{
    ArithmeticAssignmentOp, ArithmeticOp, AssignmentOp, BinaryOperator, BoolOp, ComparisonOp,
    EqualityOp, LogicOp, UnaryOperator,
};

pub trait RsExprRsUnaryExprExt {
    fn operator_type(&self, db: &RoverDb) -> UnaryOperator;
}

impl RsExprRsUnaryExprExt for PsiNode<RsUnaryExpr> {
    fn operator_type(&self, db: &RoverDb) -> UnaryOperator {
        if let Some(stub) = self.green_stub(db) {
            return stub.operator_type;
        }
        let node = self.syntax_node(db);
        if self.raw(db).is_some() {
            if node.const_().is_some() {
                UnaryOperator::RawRefConst
            } else if node.mut_().is_some() {
                UnaryOperator::RawRefMut
            } else {
                unknown_unary_operator(&self.text(db))
            }
        } else if node.mut_().is_some() {
            UnaryOperator::RefMut
        } else if node.and().is_some() {
            UnaryOperator::Ref
        } else if node.mul().is_some() {
            UnaryOperator::Deref
        } else if node.minus().is_some() {
            UnaryOperator::Minus
        } else if node.excl().is_some() {
            UnaryOperator::Not
        } else if node.box_().is_some() {
            UnaryOperator::Box
        } else {
            unknown_unary_operator(&self.text(db))
        }
    }
}

fn unknown_unary_operator(text: &str) -> UnaryOperator {
    tracing::error!("Unknown unary operator type: `{text}`");
    UnaryOperator::Ref
}

/// A binary operator that can be overloaded by implementing a trait.
pub trait OverloadableBinaryOperator {
    /// The name of the trait, like `Add`.
    fn trait_name(&self) -> &'static str;

    /// The lang item name of the trait, like `add`.
    fn item_name(&self) -> &'static str;

    /// The name of the trait method, like `add`.
    fn fn_name(&self) -> &'static str;

    /// The operator, like `+`.
    fn sign(&self) -> &'static str;

    fn find_trait(&self, db: &RoverDb, items: &KnownItems) -> Option<PsiNode<RsTraitItem>>;
}

/// Any [`OverloadableBinaryOperator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AnyOverloadableBinaryOperator {
    Arithmetic(ArithmeticOp),
    Equality(EqualityOp),
    Comparison(ComparisonOp),
    ArithmeticAssignment(ArithmeticAssignmentOp),
}

impl AnyOverloadableBinaryOperator {
    /// All overloadable binary operators.
    pub fn values() -> Vec<AnyOverloadableBinaryOperator> {
        ArithmeticOp::values()
            .iter()
            .copied()
            .map(AnyOverloadableBinaryOperator::Arithmetic)
            .chain(
                EqualityOp::values()
                    .iter()
                    .copied()
                    .map(AnyOverloadableBinaryOperator::Equality),
            )
            .chain(
                ComparisonOp::values()
                    .iter()
                    .copied()
                    .map(AnyOverloadableBinaryOperator::Comparison),
            )
            .chain(
                ArithmeticAssignmentOp::values()
                    .iter()
                    .copied()
                    .map(AnyOverloadableBinaryOperator::ArithmeticAssignment),
            )
            .collect()
    }

    fn as_dyn(&self) -> &dyn OverloadableBinaryOperator {
        match self {
            AnyOverloadableBinaryOperator::Arithmetic(op) => op,
            AnyOverloadableBinaryOperator::Equality(op) => op,
            AnyOverloadableBinaryOperator::Comparison(op) => op,
            AnyOverloadableBinaryOperator::ArithmeticAssignment(op) => op,
        }
    }
}

impl OverloadableBinaryOperator for AnyOverloadableBinaryOperator {
    fn trait_name(&self) -> &'static str {
        self.as_dyn().trait_name()
    }

    fn item_name(&self) -> &'static str {
        self.as_dyn().item_name()
    }

    fn fn_name(&self) -> &'static str {
        self.as_dyn().fn_name()
    }

    fn sign(&self) -> &'static str {
        self.as_dyn().sign()
    }

    fn find_trait(&self, db: &RoverDb, items: &KnownItems) -> Option<PsiNode<RsTraitItem>> {
        self.as_dyn().find_trait(db, items)
    }
}

impl ArithmeticOp {
    pub fn values() -> &'static [ArithmeticOp] {
        &[
            ArithmeticOp::Add,
            ArithmeticOp::Sub,
            ArithmeticOp::Mul,
            ArithmeticOp::Div,
            ArithmeticOp::Rem,
            ArithmeticOp::BitAnd,
            ArithmeticOp::BitOr,
            ArithmeticOp::BitXor,
            ArithmeticOp::Shl,
            ArithmeticOp::Shr,
        ]
    }
}

impl OverloadableBinaryOperator for ArithmeticOp {
    fn trait_name(&self) -> &'static str {
        match self {
            ArithmeticOp::Add => "Add",
            ArithmeticOp::Sub => "Sub",
            ArithmeticOp::Mul => "Mul",
            ArithmeticOp::Div => "Div",
            ArithmeticOp::Rem => "Rem",
            ArithmeticOp::BitAnd => "BitAnd",
            ArithmeticOp::BitOr => "BitOr",
            ArithmeticOp::BitXor => "BitXor",
            ArithmeticOp::Shl => "Shl",
            ArithmeticOp::Shr => "Shr",
        }
    }

    fn item_name(&self) -> &'static str {
        match self {
            ArithmeticOp::Add => "add",
            ArithmeticOp::Sub => "sub",
            ArithmeticOp::Mul => "mul",
            ArithmeticOp::Div => "div",
            ArithmeticOp::Rem => "rem",
            ArithmeticOp::BitAnd => "bitand",
            ArithmeticOp::BitOr => "bitor",
            ArithmeticOp::BitXor => "bitxor",
            ArithmeticOp::Shl => "shl",
            ArithmeticOp::Shr => "shr",
        }
    }

    fn fn_name(&self) -> &'static str {
        self.item_name()
    }

    fn sign(&self) -> &'static str {
        match self {
            ArithmeticOp::Add => "+",
            ArithmeticOp::Sub => "-",
            ArithmeticOp::Mul => "*",
            ArithmeticOp::Div => "/",
            ArithmeticOp::Rem => "%",
            ArithmeticOp::BitAnd => "&",
            ArithmeticOp::BitOr => "|",
            ArithmeticOp::BitXor => "^",
            ArithmeticOp::Shl => "<<",
            ArithmeticOp::Shr => ">>",
        }
    }

    fn find_trait(&self, db: &RoverDb, items: &KnownItems) -> Option<PsiNode<RsTraitItem>> {
        items.find_lang_item(db, self.item_name(), AutoInjectedCrates::CORE)
    }
}

impl EqualityOp {
    pub fn values() -> &'static [EqualityOp] {
        &[EqualityOp::Eq, EqualityOp::Excleq]
    }
}

impl OverloadableBinaryOperator for EqualityOp {
    fn trait_name(&self) -> &'static str {
        "PartialEq"
    }

    fn item_name(&self) -> &'static str {
        "eq"
    }

    fn fn_name(&self) -> &'static str {
        "eq"
    }

    fn sign(&self) -> &'static str {
        match self {
            EqualityOp::Eq => "==",
            EqualityOp::Excleq => "!=",
        }
    }

    fn find_trait(&self, db: &RoverDb, items: &KnownItems) -> Option<PsiNode<RsTraitItem>> {
        items.partial_eq(db)
    }
}

impl ComparisonOp {
    pub fn values() -> &'static [ComparisonOp] {
        &[
            ComparisonOp::Lt,
            ComparisonOp::Lteq,
            ComparisonOp::Gt,
            ComparisonOp::Gteq,
        ]
    }
}

impl OverloadableBinaryOperator for ComparisonOp {
    fn trait_name(&self) -> &'static str {
        "PartialOrd"
    }

    fn item_name(&self) -> &'static str {
        "partial_ord"
    }

    fn fn_name(&self) -> &'static str {
        "partial_cmp"
    }

    fn sign(&self) -> &'static str {
        match self {
            ComparisonOp::Lt => "<",
            ComparisonOp::Lteq => "<=",
            ComparisonOp::Gt => ">",
            ComparisonOp::Gteq => ">=",
        }
    }

    fn find_trait(&self, db: &RoverDb, items: &KnownItems) -> Option<PsiNode<RsTraitItem>> {
        items.partial_ord(db)
    }
}

impl ArithmeticAssignmentOp {
    pub fn values() -> &'static [ArithmeticAssignmentOp] {
        &[
            ArithmeticAssignmentOp::Andeq,
            ArithmeticAssignmentOp::Oreq,
            ArithmeticAssignmentOp::Pluseq,
            ArithmeticAssignmentOp::Minuseq,
            ArithmeticAssignmentOp::Muleq,
            ArithmeticAssignmentOp::Diveq,
            ArithmeticAssignmentOp::Remeq,
            ArithmeticAssignmentOp::Xoreq,
            ArithmeticAssignmentOp::Gtgteq,
            ArithmeticAssignmentOp::Ltlteq,
        ]
    }

    /// The binary operator the assignment operator applies, like `+` for `+=`.
    pub fn non_assign_equivalent(self) -> BinaryOperator {
        match self {
            ArithmeticAssignmentOp::Andeq => LogicOp::And.into(),
            ArithmeticAssignmentOp::Oreq => LogicOp::Or.into(),
            ArithmeticAssignmentOp::Pluseq => ArithmeticOp::Add.into(),
            ArithmeticAssignmentOp::Minuseq => ArithmeticOp::Sub.into(),
            ArithmeticAssignmentOp::Muleq => ArithmeticOp::Mul.into(),
            ArithmeticAssignmentOp::Diveq => ArithmeticOp::Div.into(),
            ArithmeticAssignmentOp::Remeq => ArithmeticOp::Rem.into(),
            ArithmeticAssignmentOp::Xoreq => ArithmeticOp::BitXor.into(),
            ArithmeticAssignmentOp::Gtgteq => ArithmeticOp::Shr.into(),
            ArithmeticAssignmentOp::Ltlteq => ArithmeticOp::Shl.into(),
        }
    }
}

impl OverloadableBinaryOperator for ArithmeticAssignmentOp {
    fn trait_name(&self) -> &'static str {
        match self {
            ArithmeticAssignmentOp::Andeq => "BitAndAssign",
            ArithmeticAssignmentOp::Oreq => "BitOrAssign",
            ArithmeticAssignmentOp::Pluseq => "AddAssign",
            ArithmeticAssignmentOp::Minuseq => "SubAssign",
            ArithmeticAssignmentOp::Muleq => "MulAssign",
            ArithmeticAssignmentOp::Diveq => "DivAssign",
            ArithmeticAssignmentOp::Remeq => "RemAssign",
            ArithmeticAssignmentOp::Xoreq => "BitXorAssign",
            ArithmeticAssignmentOp::Gtgteq => "ShrAssign",
            ArithmeticAssignmentOp::Ltlteq => "ShlAssign",
        }
    }

    fn item_name(&self) -> &'static str {
        match self {
            ArithmeticAssignmentOp::Andeq => "bitand_assign",
            ArithmeticAssignmentOp::Oreq => "bitor_assign",
            ArithmeticAssignmentOp::Pluseq => "add_assign",
            ArithmeticAssignmentOp::Minuseq => "sub_assign",
            ArithmeticAssignmentOp::Muleq => "mul_assign",
            ArithmeticAssignmentOp::Diveq => "div_assign",
            ArithmeticAssignmentOp::Remeq => "rem_assign",
            ArithmeticAssignmentOp::Xoreq => "bitxor_assign",
            ArithmeticAssignmentOp::Gtgteq => "shr_assign",
            ArithmeticAssignmentOp::Ltlteq => "shl_assign",
        }
    }

    fn fn_name(&self) -> &'static str {
        self.item_name()
    }

    fn sign(&self) -> &'static str {
        match self {
            ArithmeticAssignmentOp::Andeq => "&=",
            ArithmeticAssignmentOp::Oreq => "|=",
            ArithmeticAssignmentOp::Pluseq => "+=",
            ArithmeticAssignmentOp::Minuseq => "-=",
            ArithmeticAssignmentOp::Muleq => "*=",
            ArithmeticAssignmentOp::Diveq => "/=",
            ArithmeticAssignmentOp::Remeq => "%=",
            ArithmeticAssignmentOp::Xoreq => "^=",
            ArithmeticAssignmentOp::Gtgteq => ">>=",
            ArithmeticAssignmentOp::Ltlteq => "<<=",
        }
    }

    fn find_trait(&self, db: &RoverDb, items: &KnownItems) -> Option<PsiNode<RsTraitItem>> {
        items.find_lang_item(db, self.item_name(), AutoInjectedCrates::CORE)
    }
}

/// The category of a binary operator for type checking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BinOpCategory {
    Shortcircuit,
    Shift,
    Math,
    Bitwise,
    Comparison,
}

impl BinaryOperator {
    /// The category of the operator. Plain assignment has none.
    pub fn category(self) -> Option<BinOpCategory> {
        Some(match self {
            BinaryOperator::Arithmetic(ArithmeticOp::Shl | ArithmeticOp::Shr) => {
                BinOpCategory::Shift
            }
            BinaryOperator::Arithmetic(
                ArithmeticOp::Add
                | ArithmeticOp::Sub
                | ArithmeticOp::Mul
                | ArithmeticOp::Div
                | ArithmeticOp::Rem,
            ) => BinOpCategory::Math,
            BinaryOperator::Arithmetic(
                ArithmeticOp::BitAnd | ArithmeticOp::BitOr | ArithmeticOp::BitXor,
            ) => BinOpCategory::Bitwise,
            BinaryOperator::Bool(BoolOp::Logic(_)) => BinOpCategory::Shortcircuit,
            BinaryOperator::Bool(BoolOp::Equality(_) | BoolOp::Comparison(_)) => {
                BinOpCategory::Comparison
            }
            BinaryOperator::Assignment(AssignmentOp::ArithmeticAssignment(op)) => {
                return op.non_assign_equivalent().category();
            }
            BinaryOperator::Assignment(AssignmentOp::Eq) => return None,
        })
    }

    pub fn is_comparison_or_eq(self) -> bool {
        matches!(
            self,
            BinaryOperator::Bool(BoolOp::Equality(_) | BoolOp::Comparison(_))
        )
    }

    pub fn is_by_value(self) -> bool {
        !self.is_comparison_or_eq()
    }
}

/// The operator written as `op`, like `+=`.
fn binary_operator_from_sign(op: &str) -> Option<BinaryOperator> {
    Some(match op {
        "+" => ArithmeticOp::Add.into(),
        "-" => ArithmeticOp::Sub.into(),
        "*" => ArithmeticOp::Mul.into(),
        "/" => ArithmeticOp::Div.into(),
        "%" => ArithmeticOp::Rem.into(),
        "&" => ArithmeticOp::BitAnd.into(),
        "|" => ArithmeticOp::BitOr.into(),
        "^" => ArithmeticOp::BitXor.into(),
        "<<" => ArithmeticOp::Shl.into(),
        ">>" => ArithmeticOp::Shr.into(),
        "&&" => LogicOp::And.into(),
        "||" => LogicOp::Or.into(),
        "==" => EqualityOp::Eq.into(),
        "!=" => EqualityOp::Excleq.into(),
        ">" => ComparisonOp::Gt.into(),
        "<" => ComparisonOp::Lt.into(),
        "<=" => ComparisonOp::Lteq.into(),
        ">=" => ComparisonOp::Gteq.into(),
        "=" => AssignmentOp::Eq.into(),
        "&=" => ArithmeticAssignmentOp::Andeq.into(),
        "|=" => ArithmeticAssignmentOp::Oreq.into(),
        "+=" => ArithmeticAssignmentOp::Pluseq.into(),
        "-=" => ArithmeticAssignmentOp::Minuseq.into(),
        "*=" => ArithmeticAssignmentOp::Muleq.into(),
        "/=" => ArithmeticAssignmentOp::Diveq.into(),
        "%=" => ArithmeticAssignmentOp::Remeq.into(),
        "^=" => ArithmeticAssignmentOp::Xoreq.into(),
        ">>=" => ArithmeticAssignmentOp::Gtgteq.into(),
        "<<=" => ArithmeticAssignmentOp::Ltlteq.into(),
        _ => return None,
    })
}

pub trait RsExprRsBinaryOpExt {
    fn operator_type(&self, db: &RoverDb) -> BinaryOperator;
}

impl RsExprRsBinaryOpExt for PsiNode<RsBinaryOp> {
    fn operator_type(&self, db: &RoverDb) -> BinaryOperator {
        let op = self.op(db);
        binary_operator_from_sign(&op).unwrap_or_else(|| {
            tracing::error!("Unknown binary operator type: `{op}`");
            AssignmentOp::Eq.into()
        })
    }
}

pub trait RsExprRsBinaryExprExt {
    /// The operator token.
    fn operator(&self, db: &RoverDb) -> SyntaxToken;

    fn operator_type(&self, db: &RoverDb) -> BinaryOperator;
}

impl RsExprRsBinaryExprExt for PsiNode<RsBinaryExpr> {
    fn operator(&self, db: &RoverDb) -> SyntaxToken {
        binary_op(self, db).operator(db)
    }

    fn operator_type(&self, db: &RoverDb) -> BinaryOperator {
        binary_op(self, db).operator_type(db)
    }
}

fn binary_op(expr: &PsiNode<RsBinaryExpr>, db: &RoverDb) -> PsiNode<RsBinaryOp> {
    expr.binary_op(db)
        .expect("invariant: a binary expression has an operator")
}

/// The kind of a const context an expression is in.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RsConstContextKind {
    Constant(PsiNode<RsConstant>),
    ConstFn(PsiNode<RsFunction>),
    EnumVariantDiscriminant(PsiNode<RsEnumVariant>),
    ArraySize,
    ConstGenericArgument,
}

pub trait RsExprExt {
    /// The operand of `&expr` or `&mut expr`, the expression itself otherwise.
    fn unwrap_reference(&self, db: &RoverDb) -> PsiNode<RsExpr>;

    fn is_in_const_context(&self, db: &RoverDb) -> bool {
        self.classify_const_context(db).is_some()
    }

    /// The const context the expression is in: a constant, a const function, an enum variant
    /// discriminant, an array size or a const generic argument.
    fn classify_const_context(&self, db: &RoverDb) -> Option<RsConstContextKind>;

    /// Whether the expression is in an `unsafe` block or an unsafe function.
    fn is_in_unsafe_context(&self, db: &RoverDb) -> bool;

    /// Whether the expression is `a = b`.
    fn is_assign_binary_expr(&self, db: &RoverDb) -> bool;

    /// Whether the expression is the tail expression of a block.
    fn is_tail_expr(&self, db: &RoverDb) -> bool;

    /// Whether evaluating the expression can have side effects.
    fn has_side_effects(&self, db: &RoverDb) -> bool;
}

impl RsExprExt for PsiNode<RsExpr> {
    fn unwrap_reference(&self, db: &RoverDb) -> PsiNode<RsExpr> {
        self.cast::<RsUnaryExpr>()
            .filter(|unary| {
                matches!(
                    unary.operator_type(db),
                    UnaryOperator::Ref | UnaryOperator::RefMut
                )
            })
            .and_then(|unary| unary.expr(db))
            .unwrap_or_else(|| self.clone())
    }

    fn classify_const_context(&self, db: &RoverDb) -> Option<RsConstContextKind> {
        for context in self.contexts(db) {
            if let Some(constant) = context.cast::<RsConstant>() {
                return constant
                    .is_const(db)
                    .then_some(RsConstContextKind::Constant(constant));
            }
            if let Some(function) = context.cast::<RsFunction>() {
                return function
                    .is_const(db)
                    .then_some(RsConstContextKind::ConstFn(function));
            }
            if context.cast::<RsVariantDiscriminant>().is_some() {
                let variant = context.parent(db)?.cast::<RsEnumVariant>()?;
                return Some(RsConstContextKind::EnumVariantDiscriminant(variant));
            }
            if let Some(expr) = context.cast::<RsExpr>() {
                let Some(parent) = expr.parent(db) else {
                    continue;
                };
                if let Some(array_type) = parent.cast::<RsArrayType>() {
                    if array_type.expr(db).as_ref() == Some(&expr) {
                        return Some(RsConstContextKind::ArraySize);
                    }
                } else if let Some(array_expr) = parent.cast::<RsArrayExpr>() {
                    if array_expr.size_expr(db).as_ref() == Some(&expr) {
                        return Some(RsConstContextKind::ArraySize);
                    }
                } else if parent.cast::<RsTypeArgumentList>().is_some() {
                    return Some(RsConstContextKind::ConstGenericArgument);
                }
            } else if AnyRsItemElement::from_psi_node(context).is_some() {
                return None;
            }
        }
        None
    }

    fn is_in_unsafe_context(&self, db: &RoverDb) -> bool {
        for context in self.contexts(db) {
            if let Some(block) = context.cast::<RsBlockExpr>() {
                if block.is_unsafe(db) {
                    return true;
                }
            } else if let Some(function) = context.cast::<RsFunction>() {
                return function.is_actually_unsafe(db);
            }
        }
        false
    }

    fn is_assign_binary_expr(&self, db: &RoverDb) -> bool {
        self.cast::<RsBinaryExpr>()
            .is_some_and(|binary| matches!(binary.operator_type(db), BinaryOperator::Assignment(_)))
    }

    fn is_tail_expr(&self, db: &RoverDb) -> bool {
        self.parent(db)
            .and_then(|parent| parent.cast::<RsExprStmt>())
            .is_some_and(|stmt| stmt.is_tail_stmt(db))
    }

    fn has_side_effects(&self, db: &RoverDb) -> bool {
        let Some(kind) = SyntaxKind::from_raw(self.raw_kind()) else {
            return true;
        };
        let any_side_effects =
            |exprs: Vec<PsiNode<RsExpr>>| exprs.iter().any(|expr| expr.has_side_effects(db));
        let operand_side_effects =
            |expr: Option<PsiNode<RsExpr>>| expr.is_some_and(|expr| expr.has_side_effects(db));
        match kind {
            SyntaxKind::UNIT_EXPR | SyntaxKind::LIT_EXPR | SyntaxKind::PATH_EXPR => false,
            SyntaxKind::PAREN_EXPR => {
                operand_side_effects(self.cast::<RsParenExpr>().and_then(|e| e.expr(db)))
            }
            SyntaxKind::CAST_EXPR => {
                operand_side_effects(self.cast::<RsCastExpr>().and_then(|e| e.expr(db)))
            }
            SyntaxKind::DOT_EXPR => self.cast::<RsDotExpr>().is_some_and(|dot| {
                dot.syntax_node(db).method_call().is_some() || operand_side_effects(dot.expr(db))
            }),
            SyntaxKind::TUPLE_EXPR => self
                .cast::<RsTupleExpr>()
                .is_some_and(|tuple| any_side_effects(tuple.expr_list(db))),
            SyntaxKind::STRUCT_LITERAL => self.cast::<RsStructLiteral>().is_some_and(|literal| {
                literal
                    .syntax_node(db)
                    .struct_literal_body()
                    .is_some_and(|body| {
                        body.struct_literal_field_list()
                            .filter_map(|field| field.expr())
                            .any(|expr| PsiNode::new(expr).has_side_effects(db))
                    })
            }),
            SyntaxKind::BINARY_EXPR => self
                .cast::<RsBinaryExpr>()
                .is_some_and(|binary| any_side_effects(binary.expr_list(db))),
            SyntaxKind::UNARY_EXPR => {
                operand_side_effects(self.cast::<RsUnaryExpr>().and_then(|e| e.expr(db)))
            }
            _ => true,
        }
    }
}

/// The expression inside any number of parentheses.
pub fn unwrap_paren_exprs(db: &RoverDb, expr: &PsiNode<RsExpr>) -> PsiNode<RsExpr> {
    let mut expr = expr.clone();
    while let Some(wrapped) = expr.cast::<RsParenExpr>().and_then(|paren| paren.expr(db)) {
        expr = wrapped;
    }
    expr
}
