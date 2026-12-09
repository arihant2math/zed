//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/Utils.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsBindingMode;
use rover_syntax::red::SyntaxToken;

use crate::mir::mir_builder::MirBuildError;
use crate::mir::schemas::{CastKind, MirCastTy, MirOperand, MirRvalue, MirSpan};
use crate::psi::element::{PsiElement, PsiNode};
use crate::psi::ext::ArithmeticOp;
use crate::thir::LocalVar;
use crate::types::regions::{Scope, ScopeTree};
use crate::types::ty::{Mutability, Ty, TyInteger, TyKind};

pub trait UtilsTyExt {
    fn is_signed(&self) -> bool;
    fn needs_drop(&self) -> bool;
}

impl UtilsTyExt for Ty {
    fn is_signed(&self) -> bool {
        matches!(
            self.kind(),
            TyKind::Integer(
                TyInteger::I8
                    | TyInteger::I16
                    | TyInteger::I32
                    | TyInteger::I64
                    | TyInteger::I128
                    | TyInteger::ISize,
                _
            )
        )
    }

    fn needs_drop(&self) -> bool {
        match self.kind() {
            TyKind::Never
            | TyKind::Unit(_)
            | TyKind::Bool(_)
            | TyKind::Char(_)
            | TyKind::Str(_)
            | TyKind::Integer(..)
            | TyKind::Float(..) => false,
            TyKind::Tuple(tuple) => tuple.types.iter().any(|it| it.needs_drop()),
            TyKind::Adt(_) => false,
            TyKind::Reference(_) => false,
            TyKind::FunctionDef(_) | TyKind::FunctionPointer(_) | TyKind::Closure(_) => false,
            _ => true,
        }
    }
}

pub trait UtilsTyIntegerExt {
    fn min_value(self) -> i64;
}

impl UtilsTyIntegerExt for TyInteger {
    fn min_value(self) -> i64 {
        debug_assert!(Ty::integer(self).is_signed());
        i64::from(i32::MIN)
    }
}

pub trait UtilsPsiElementExt {
    fn as_span(&self) -> MirSpan;
    fn as_start_span(&self) -> MirSpan;
}

impl<T: PsiElement + ?Sized> UtilsPsiElementExt for T {
    fn as_span(&self) -> MirSpan {
        MirSpan::Full(self.psi().into())
    }

    fn as_start_span(&self) -> MirSpan {
        MirSpan::Start(self.psi().into())
    }
}

pub trait UtilsArithmeticOpExt {
    fn is_checkable(&self) -> bool;
}

impl UtilsArithmeticOpExt for ArithmeticOp {
    fn is_checkable(&self) -> bool {
        matches!(
            self,
            ArithmeticOp::Add
                | ArithmeticOp::Sub
                | ArithmeticOp::Mul
                | ArithmeticOp::Shl
                | ArithmeticOp::Shr
        )
    }
}

pub trait UtilsScopeExt {
    fn span(&self) -> MirSpan;
}

impl UtilsScopeExt for Scope {
    fn span(&self) -> MirSpan {
        self.element().as_span()
    }
}

/// A binding mode of a pattern binding, which is absent from the syntax tree in the case of
/// e.g. `let x = 3`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsBindingModeWrapper(Option<PsiNode<RsBindingMode>>);

impl RsBindingModeWrapper {
    pub fn new(binding_mode: Option<PsiNode<RsBindingMode>>) -> RsBindingModeWrapper {
        RsBindingModeWrapper(binding_mode)
    }

    pub fn mut_(&self, db: &RoverDb) -> Option<SyntaxToken> {
        self.0.as_ref().and_then(|it| it.syntax_node(db).mut_())
    }

    pub fn ref_(&self, db: &RoverDb) -> Option<SyntaxToken> {
        self.0.as_ref().and_then(|it| it.syntax_node(db).ref_())
    }

    pub fn mutability(&self, db: &RoverDb) -> Mutability {
        if self.mut_(db).is_none() {
            Mutability::Immutable
        } else {
            Mutability::Mutable
        }
    }
}

pub trait UtilsRsBindingModeExt {
    fn wrapper(self) -> RsBindingModeWrapper;
}

impl UtilsRsBindingModeExt for Option<PsiNode<RsBindingMode>> {
    fn wrapper(self) -> RsBindingModeWrapper {
        RsBindingModeWrapper::new(self)
    }
}

pub trait UtilsScopeTreeExt {
    fn get_variable_scope(&self, variable: &LocalVar) -> Option<Scope>;
}

impl UtilsScopeTreeExt for ScopeTree {
    fn get_variable_scope(&self, variable: &LocalVar) -> Option<Scope> {
        match variable {
            LocalVar::FromPatBinding(pat) => self.get_variable_scope_rs_pat_binding(pat),
            LocalVar::FromSelfParameter(self_) => self.get_variable_scope_rs_self_parameter(self_),
        }
    }
}

impl MirRvalue {
    /// The cast of `operand` of type `from_ty` to `ty`, whose cast type is `cast_ty`.
    pub fn create_cast(
        from_ty: Option<&MirCastTy>,
        cast_ty: Option<&MirCastTy>,
        operand: MirOperand,
        ty: Ty,
    ) -> Result<MirRvalue, MirBuildError> {
        match (from_ty, cast_ty) {
            (Some(MirCastTy::Int(_)), Some(MirCastTy::Int(_))) => Ok(MirRvalue::Cast {
                operand,
                ty,
                kind: CastKind::IntToInt,
            }),
            _ => Err(MirBuildError::NotImplemented(
                "casts other than integer to integer",
            )),
        }
    }
}
