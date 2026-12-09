//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/infer/Expectation.kt

use rover_db::RoverDb;

use crate::types::infer::type_inference::RsInferenceContext;
use crate::types::ty::{Ty, TyKind};

/// When type-checking an expression, we propagate downward whatever type hint we are able in
/// the form of an [`Expectation`].
///
/// Follows <https://github.com/rust-lang/rust/blob/master/compiler/rustc_typeck/src/check/expectation.rs#L11>
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[allow(clippy::enum_variant_names)]
pub enum Expectation {
    /// We know nothing about what type this expression should have.
    NoExpectation,
    /// This expression should have the type given (or some subtype).
    ExpectHasType(Ty),
    /// This expression will be cast to the `Ty`.
    ExpectCastableToType(Ty),
    /// This rvalue expression will be wrapped in `&` or `Box` and coerced to `&Ty` or
    /// `Box<Ty>`, respectively. `Ty` is `[A]` or `Trait`.
    ExpectRvalueLikeUnsized(Ty),
}

impl Expectation {
    fn resolve(&self, ctx: &RsInferenceContext<'_>) -> Expectation {
        match self {
            Expectation::ExpectHasType(ty) => {
                Expectation::ExpectHasType(ctx.resolve_type_vars_if_possible(ty))
            }
            Expectation::ExpectCastableToType(ty) => {
                Expectation::ExpectCastableToType(ctx.resolve_type_vars_if_possible(ty))
            }
            Expectation::ExpectRvalueLikeUnsized(ty) => {
                Expectation::ExpectRvalueLikeUnsized(ctx.resolve_type_vars_if_possible(ty))
            }
            Expectation::NoExpectation => self.clone(),
        }
    }

    pub fn ty_as_nullable(&self, ctx: &RsInferenceContext<'_>) -> Option<Ty> {
        match self.resolve(ctx) {
            Expectation::ExpectHasType(ty)
            | Expectation::ExpectCastableToType(ty)
            | Expectation::ExpectRvalueLikeUnsized(ty) => Some(ty),
            Expectation::NoExpectation => None,
        }
    }

    /// It sometimes happens that we want to turn an expectation into a **hard constraint**
    /// (i.e., something that must be satisfied for the program to type-check). `only_has_ty`
    /// will return such a constraint, if it exists.
    pub fn only_has_ty(&self, ctx: &RsInferenceContext<'_>) -> Option<Ty> {
        match self {
            Expectation::ExpectHasType(ty) => Some(ctx.resolve_type_vars_if_possible(ty)),
            _ => None,
        }
    }

    /// Provides an expectation for an rvalue expression given an *optional* hint, which is not
    /// required for type safety (the resulting type might be checked higher up, as is the case
    /// with `&expr` and `box expr`), but is useful in determining the concrete type.
    ///
    /// The primary use case is where the expected type is a fat pointer, like `&[isize]`. For
    /// example, consider the following statement:
    ///
    /// ```text
    /// let x: &[isize] = &[1, 2, 3];
    /// ```
    ///
    /// In this case, the expected type for the `&[1, 2, 3]` expression is `&[isize]`. If however
    /// we were to say that `[1, 2, 3]` has the expectation `ExpectHasType([isize])`, that would
    /// be too strong -- `[1, 2, 3]` does not have the type `[isize]` but rather `[isize; 3]`. It
    /// is only the `&[1, 2, 3]` expression as a whole that can be coerced to the type
    /// `&[isize]`. Therefore, we propagate this more limited hint, which still is useful,
    /// because it informs integer literals and the like.
    pub fn rvalue_hint(db: &RoverDb, ty: Ty) -> Expectation {
        let tail = ty.struct_tail(db);
        match tail.as_ref().unwrap_or(&ty).kind() {
            TyKind::Unknown => Expectation::NoExpectation,
            TyKind::Slice(_) | TyKind::TraitObject(_) | TyKind::Str(_) => {
                Expectation::ExpectRvalueLikeUnsized(ty)
            }
            _ => Expectation::ExpectHasType(ty),
        }
    }

    pub fn maybe_has_type(ty: Option<Ty>) -> Expectation {
        match ty {
            Some(ty) if !matches!(ty.kind(), TyKind::Unknown) => Expectation::ExpectHasType(ty),
            _ => Expectation::NoExpectation,
        }
    }
}
