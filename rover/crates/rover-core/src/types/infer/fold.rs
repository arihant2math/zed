//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/infer/Fold.kt
//!
//! [`TypeFolder`](crate::types::ty::TypeFolder), [`TypeVisitor`](crate::types::ty::TypeVisitor)
//! and [`TypeFoldable`] themselves live next to [`Ty`] in `types::ty`; this module provides the
//! folding utilities built on top of them.

use crate::resolve::ImplLookup;
use crate::types::consts::const_::{Const, ConstKind, CtConstParameter, CtInferVar};
use crate::types::infer::type_inference::RsInferenceContext;
use crate::types::regions::region::Region;
use crate::types::substitution::Substitution;
use crate::types::ty::{
    HAS_CT_INFER_MASK, HAS_CT_PARAMETER_MASK, HAS_CT_UNEVALUATED_MASK, HAS_RE_EARLY_BOUND_MASK,
    HAS_TY_INFER_MASK, HAS_TY_OPAQUE_MASK, HAS_TY_PLACEHOLDER_MASK, HAS_TY_PROJECTION_MASK,
    HAS_TY_TYPE_PARAMETER_MASK, Kind, Ty, TyInfer, TyKind, TyProjection, TyTypeParameter,
    TypeFlags, TypeFoldable, TypeFolder, TypeVisitable, TypeVisitor,
};
use crate::utils::evaluation::ConstExprEvaluatorTypeFoldableExt;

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
        struct Folder<F>(F);

        impl<F: FnMut(&TyInfer) -> Ty> TypeFolder for Folder<F> {
            fn fold_ty(&mut self, ty: Ty) -> Ty {
                let folded = match ty.kind() {
                    TyKind::Infer(infer) => (self.0)(infer),
                    _ => ty,
                };
                if folded.has_ty_infer() {
                    folded.super_fold_with(self)
                } else {
                    folded
                }
            }
        }

        self.fold_with(&mut Folder(folder))
    }

    /// Deeply replace a [`TyPlaceholder`](crate::types::ty::TyPlaceholder) with a fresh
    /// [`TyInfer::TyVar`].
    fn fold_ty_placeholder_with_ty_infer(&self) -> Self {
        struct Folder;

        impl TypeFolder for Folder {
            fn fold_ty(&mut self, ty: Ty) -> Ty {
                let folded = match ty.kind() {
                    TyKind::Placeholder(_) => TyInfer::ty_var(Some(ty.clone())),
                    _ => ty,
                };
                if folded.has_ty_placeholder() {
                    folded.super_fold_with(self)
                } else {
                    folded
                }
            }
        }

        self.fold_with(&mut Folder)
    }

    /// Deeply replace any [`CtInferVar`] with the function `folder`.
    fn fold_ct_infer_with(&self, folder: impl FnMut(&CtInferVar) -> Const) -> Self {
        struct Folder<F>(F);

        impl<F: FnMut(&CtInferVar) -> Const> TypeFolder for Folder<F> {
            fn fold_ty(&mut self, ty: Ty) -> Ty {
                if ty.has_ct_infer() {
                    ty.super_fold_with(self)
                } else {
                    ty
                }
            }

            fn fold_const(&mut self, const_: Const) -> Const {
                let folded = match const_.kind() {
                    ConstKind::InferVar(infer) => (self.0)(infer),
                    _ => const_,
                };
                if folded.has_ct_infer() {
                    folded.super_fold_with(self)
                } else {
                    folded
                }
            }
        }

        self.fold_with(&mut Folder(folder)).try_evaluate()
    }

    /// Deeply replace any [`CtConstParameter`] with the function `folder`.
    fn fold_ct_const_parameter_with(&self, folder: impl FnMut(&CtConstParameter) -> Const) -> Self {
        struct Folder<F>(F);

        impl<F: FnMut(&CtConstParameter) -> Const> TypeFolder for Folder<F> {
            fn fold_ty(&mut self, ty: Ty) -> Ty {
                if ty.has_ct_const_parameters() {
                    ty.super_fold_with(self)
                } else {
                    ty
                }
            }

            fn fold_const(&mut self, const_: Const) -> Const {
                match const_.kind() {
                    ConstKind::ConstParameter(parameter) => (self.0)(parameter),
                    _ if const_.has_ct_const_parameters() => const_.super_fold_with(self),
                    _ => const_,
                }
            }
        }

        self.fold_with(&mut Folder(folder)).try_evaluate()
    }

    /// Deeply replace any [`TyProjection`] with the function `folder`.
    fn fold_ty_projection_with(&self, folder: impl FnMut(&TyProjection) -> Ty) -> Self {
        struct Folder<F>(F);

        impl<F: FnMut(&TyProjection) -> Ty> TypeFolder for Folder<F> {
            fn fold_ty(&mut self, ty: Ty) -> Ty {
                if let TyKind::Projection(projection) = ty.kind() {
                    let folded = if projection.type_.has_ty_projection()
                        || projection.trait_.has_ty_projection()
                    {
                        TyProjection {
                            type_: projection.type_.fold_with(self),
                            trait_: projection.trait_.fold_with(self),
                            target: projection.target.fold_with(self),
                        }
                    } else {
                        projection.clone()
                    };
                    (self.0)(&folded)
                } else if ty.has_ty_projection() {
                    ty.super_fold_with(self)
                } else {
                    ty
                }
            }
        }

        self.fold_with(&mut Folder(folder))
    }

    /// Deeply replace any [`TyTypeParameter`],
    /// [`ReEarlyBound`](crate::types::regions::region::ReEarlyBound) and [`CtConstParameter`]
    /// by `subst` mapping.
    fn substitute(&self, subst: &Substitution) -> Self {
        struct Folder<'a>(&'a Substitution);

        impl TypeFolder for Folder<'_> {
            fn fold_ty(&mut self, ty: Ty) -> Ty {
                match ty.kind() {
                    TyKind::TypeParameter(parameter) => self
                        .0
                        .get_ty_type_parameter(parameter)
                        .cloned()
                        .unwrap_or(ty),
                    _ if ty.needs_subst() => ty.super_fold_with(self),
                    _ => ty,
                }
            }

            fn fold_region(&mut self, region: Region) -> Region {
                match &region {
                    Region::ReEarlyBound(it) => {
                        self.0.get_re_early_bound(it).cloned().unwrap_or(region)
                    }
                    _ => region,
                }
            }

            fn fold_const(&mut self, const_: Const) -> Const {
                match const_.kind() {
                    ConstKind::ConstParameter(parameter) => self
                        .0
                        .get_ct_const_parameter(parameter)
                        .cloned()
                        .unwrap_or(const_),
                    _ if const_.has_ct_const_parameters() => const_.super_fold_with(self),
                    _ => const_,
                }
            }
        }

        self.fold_with(&mut Folder(subst)).try_evaluate()
    }

    fn substitute_or_unknown(&self, subst: &Substitution) -> Self {
        struct Folder<'a>(&'a Substitution);

        impl TypeFolder for Folder<'_> {
            fn fold_ty(&mut self, ty: Ty) -> Ty {
                match ty.kind() {
                    TyKind::TypeParameter(parameter) => self
                        .0
                        .get_ty_type_parameter(parameter)
                        .cloned()
                        .unwrap_or_else(Ty::unknown),
                    _ if ty.needs_subst() => ty.super_fold_with(self),
                    _ => ty,
                }
            }

            fn fold_region(&mut self, region: Region) -> Region {
                match &region {
                    Region::ReEarlyBound(it) => self
                        .0
                        .get_re_early_bound(it)
                        .cloned()
                        .unwrap_or(Region::ReUnknown),
                    _ => Region::ReUnknown,
                }
            }

            fn fold_const(&mut self, const_: Const) -> Const {
                match const_.kind() {
                    ConstKind::ConstParameter(parameter) => self
                        .0
                        .get_ct_const_parameter(parameter)
                        .cloned()
                        .unwrap_or_else(Const::unknown),
                    _ if const_.has_ct_const_parameters() => const_.super_fold_with(self),
                    _ => const_,
                }
            }
        }

        self.fold_with(&mut Folder(subst)).try_evaluate()
    }

    fn substitute_and_normalize_or_unknown<'db>(
        &self,
        subst: &Substitution,
        ctx: &RsInferenceContext<'db>,
        lookup: &ImplLookup<'db>,
        recursion_depth: usize,
    ) -> Self {
        let substituted = self.substitute_or_unknown(subst);
        let normalized = ctx.normalize_associated_types_in(lookup, &substituted, recursion_depth);
        ctx.fulfill
            .register_predicate_obligations(ctx, normalized.obligations);
        normalized.value
    }

    /// Whether some type inside `self` (at any depth) satisfies `predicate`; this replaces the
    /// check against a list of `Ty` classes.
    fn contains_ty_of_class(&self, predicate: impl Fn(&Ty) -> bool) -> bool {
        struct Visitor<P>(P);

        impl<P: Fn(&Ty) -> bool> TypeVisitor for Visitor<P> {
            fn visit_ty(&mut self, ty: &Ty) -> bool {
                (self.0)(ty) || ty.super_visit_with(self)
            }
        }

        self.visit_with(&mut Visitor(predicate))
    }

    /// Whether some constant inside `self` satisfies `predicate`; this replaces the check
    /// against a list of `Const` classes.
    fn contains_const_of_class(&self, predicate: impl Fn(&Const) -> bool) -> bool {
        struct Visitor<P>(P);

        impl<P: Fn(&Const) -> bool> TypeVisitor for Visitor<P> {
            fn visit_ty(&mut self, ty: &Ty) -> bool {
                ty.super_visit_with(self)
            }

            fn visit_const(&mut self, const_: &Const) -> bool {
                (self.0)(const_)
            }
        }

        self.visit_with(&mut Visitor(predicate))
    }

    fn collect_infer_tys(&self) -> Vec<TyInfer> {
        let mut list = Vec::new();
        self.visit_infer_tys(|it| {
            list.push(it.clone());
            false
        });
        list
    }

    fn visit_infer_tys(&self, visitor: impl FnMut(&TyInfer) -> bool) -> bool {
        struct Visitor<V>(V);

        impl<V: FnMut(&TyInfer) -> bool> TypeVisitor for Visitor<V> {
            fn visit_ty(&mut self, ty: &Ty) -> bool {
                match ty.kind() {
                    TyKind::Infer(infer) => (self.0)(infer),
                    _ if ty.has_ty_infer() => ty.super_visit_with(self),
                    _ => false,
                }
            }
        }

        self.visit_with(&mut Visitor(visitor))
    }

    fn visit_type_parameters(&self, visitor: impl FnMut(&TyTypeParameter) -> bool) -> bool {
        struct Visitor<V>(V);

        impl<V: FnMut(&TyTypeParameter) -> bool> TypeVisitor for Visitor<V> {
            fn visit_ty(&mut self, ty: &Ty) -> bool {
                match ty.kind() {
                    TyKind::TypeParameter(parameter) => (self.0)(parameter),
                    _ if ty.has_ty_type_parameters() => ty.super_visit_with(self),
                    _ => false,
                }
            }
        }

        self.visit_with(&mut Visitor(visitor))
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
