//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/infer/Fold.kt
//!
//! [`TypeFolder`](crate::types::ty::TypeFolder), [`TypeVisitor`](crate::types::ty::TypeVisitor)
//! and [`TypeFoldable`] themselves live next to [`Ty`] in `types::ty`; this module provides the
//! folding utilities built on top of them.

use crate::resolve::ImplLookup;
use crate::types::consts::const_::{Const, CtConstParameter, CtInferVar};
use crate::types::infer::type_inference::RsInferenceContext;
use crate::types::substitution::Substitution;
use crate::types::ty::{
    HAS_CT_INFER_MASK, HAS_CT_PARAMETER_MASK, HAS_CT_UNEVALUATED_MASK, HAS_RE_EARLY_BOUND_MASK,
    HAS_TY_INFER_MASK, HAS_TY_OPAQUE_MASK, HAS_TY_PLACEHOLDER_MASK, HAS_TY_PROJECTION_MASK,
    HAS_TY_TYPE_PARAMETER_MASK, Ty, TyInfer, TyProjection, TyTypeParameter, TypeFlags,
    TypeFoldable,
};

/// `true` if there are inference variables.
pub const NEEDS_INFER: TypeFlags = HAS_TY_INFER_MASK.union(HAS_CT_INFER_MASK);

/// `true` if there are constants that can be evaluated further.
pub const NEEDS_EVAL: TypeFlags = HAS_CT_UNEVALUATED_MASK.union(HAS_CT_PARAMETER_MASK);

/// `true` if there are generic parameters to substitute.
pub const NEEDS_SUBST: TypeFlags = HAS_TY_TYPE_PARAMETER_MASK
    .union(HAS_RE_EARLY_BOUND_MASK)
    .union(HAS_CT_PARAMETER_MASK);

/// `true` if there are "names" of types and regions and so forth that are local to a
/// particular fn.
pub const HAS_FREE_LOCAL_NAMES: TypeFlags = HAS_TY_TYPE_PARAMETER_MASK
    .union(HAS_CT_PARAMETER_MASK)
    .union(HAS_TY_INFER_MASK)
    .union(HAS_CT_INFER_MASK)
    .union(HAS_TY_OPAQUE_MASK);

/// Folding and visiting utilities available on every [`TypeFoldable`] value.
pub trait FoldExt: TypeFoldable {
    /// Deeply replace any [`TyInfer`] with the function `folder`.
    fn fold_ty_infer_with(&self, folder: impl FnMut(&TyInfer) -> Ty) -> Self {
        todo!()
    }

    /// Deeply replace a [`TyPlaceholder`](crate::types::ty::TyPlaceholder) with a fresh
    /// [`TyInfer::TyVar`].
    fn fold_ty_placeholder_with_ty_infer(&self) -> Self {
        todo!()
    }

    /// Deeply replace any [`CtInferVar`] with the function `folder`.
    fn fold_ct_infer_with(&self, folder: impl FnMut(&CtInferVar) -> Const) -> Self {
        todo!()
    }

    /// Deeply replace any [`CtConstParameter`] with the function `folder`.
    fn fold_ct_const_parameter_with(&self, folder: impl FnMut(&CtConstParameter) -> Const) -> Self {
        todo!()
    }

    /// Deeply replace any [`TyProjection`] with the function `folder`.
    fn fold_ty_projection_with(&self, folder: impl FnMut(&TyProjection) -> Ty) -> Self {
        todo!()
    }

    /// Deeply replace any [`TyTypeParameter`],
    /// [`ReEarlyBound`](crate::types::regions::region::ReEarlyBound) and [`CtConstParameter`]
    /// by `subst` mapping.
    fn substitute(&self, subst: &Substitution) -> Self {
        todo!()
    }

    fn substitute_or_unknown(&self, subst: &Substitution) -> Self {
        todo!()
    }

    fn substitute_and_normalize_or_unknown(
        &self,
        subst: &Substitution,
        ctx: &RsInferenceContext<'_>,
        lookup: &ImplLookup<'_>,
        recursion_depth: usize,
    ) -> Self {
        todo!()
    }

    /// Whether some type inside `self` (at any depth) satisfies `predicate`; this replaces the
    /// check against a list of `Ty` classes.
    fn contains_ty_of_class(&self, predicate: impl Fn(&Ty) -> bool) -> bool {
        todo!()
    }

    /// Whether some constant inside `self` satisfies `predicate`; this replaces the check
    /// against a list of `Const` classes.
    fn contains_const_of_class(&self, predicate: impl Fn(&Const) -> bool) -> bool {
        todo!()
    }

    fn collect_infer_tys(&self) -> Vec<TyInfer> {
        todo!()
    }

    fn visit_infer_tys(&self, visitor: impl FnMut(&TyInfer) -> bool) -> bool {
        todo!()
    }

    fn visit_type_parameters(&self, visitor: impl FnMut(&TyTypeParameter) -> bool) -> bool {
        todo!()
    }

    fn has_ty_infer(&self) -> bool {
        self.has_type_flags(HAS_TY_INFER_MASK)
    }

    fn has_ty_type_parameters(&self) -> bool {
        self.has_type_flags(HAS_TY_TYPE_PARAMETER_MASK)
    }

    fn has_ty_projection(&self) -> bool {
        self.has_type_flags(HAS_TY_PROJECTION_MASK)
    }

    fn has_re_early_bounds(&self) -> bool {
        self.has_type_flags(HAS_RE_EARLY_BOUND_MASK)
    }

    fn has_ct_infer(&self) -> bool {
        self.has_type_flags(HAS_CT_INFER_MASK)
    }

    fn has_ct_const_parameters(&self) -> bool {
        self.has_type_flags(HAS_CT_PARAMETER_MASK)
    }

    fn has_ty_placeholder(&self) -> bool {
        self.has_type_flags(HAS_TY_PLACEHOLDER_MASK)
    }

    fn needs_infer(&self) -> bool {
        self.has_type_flags(NEEDS_INFER)
    }

    fn needs_subst(&self) -> bool {
        self.has_type_flags(NEEDS_SUBST)
    }

    fn needs_eval(&self) -> bool {
        self.has_type_flags(NEEDS_EVAL)
    }

    /// Indicates whether this value references only 'global' generic parameters that are the
    /// same regardless of what fn we are in. This is used for caching.
    fn is_global(&self) -> bool {
        !self.has_type_flags(HAS_FREE_LOCAL_NAMES)
    }
}

impl<T: TypeFoldable> FoldExt for T {}
