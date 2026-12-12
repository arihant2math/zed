//! Resolution of inference variables.

use super::*;

impl<'db> RsInferenceContext<'db> {
    pub fn shallow_resolve<T: TypeFoldable>(&self, value: &T) -> T {
        value.fold_with(&mut ShallowResolver { ctx: self })
    }

    pub fn resolve_type_vars_with_obligations(&self, lookup: &ImplLookup<'db>, ty: &Ty) -> Ty {
        if !ty.needs_infer() {
            return ty.clone();
        }
        let ty_res = self.resolve_type_vars_if_possible(ty);
        if !ty_res.needs_infer() {
            return ty_res;
        }
        self.fulfill.select_where_possible(self, lookup);
        self.resolve_type_vars_if_possible(&ty_res)
    }

    pub fn resolve_type_vars_if_possible<T: TypeFoldable>(&self, value: &T) -> T {
        value.fold_with(&mut OpportunisticVarResolver { ctx: self })
    }

    /// Full type resolution replaces all type and const variables with their concrete results.
    pub fn fully_resolve<T: TypeFoldable>(&self, value: &T) -> T {
        let resolved = value.fold_with(&mut FullTypeResolver { ctx: self });
        debug_assert!(!resolved.has_ty_placeholder());
        resolved
    }

    /// Similar to [`Self::fully_resolve`], but replaces unresolved [`TyInfer::TyVar`] to its
    /// [`TyVar::origin`] instead of `TyUnknown`.
    pub fn fully_resolve_with_origins<T: TypeFoldable>(&self, value: &T) -> T {
        value.fold_with(&mut FullTypeWithOriginsResolver { ctx: self })
    }

    pub fn type_var_for_param(&self, ty: TyTypeParameter) -> Ty {
        TyInfer::ty_var(Some(Ty::from(ty)))
    }

    pub fn const_var_for_param(&self, const_: CtConstParameter) -> Const {
        let origin = Const::new(ConstKind::ConstParameter(const_));
        Const::new(ConstKind::InferVar(CtInferVar::new(Some(origin))))
    }

    pub(super) fn has_unresolved_type_vars<T: TypeFoldable>(&self, ty: &T) -> bool {
        ty.visit_with(&mut UnresolvedTypeVarsVisitor { ctx: self })
    }

    pub fn has_resolvable_type_vars<T: TypeFoldable>(&self, ty: &T) -> bool {
        ty.visit_infer_tys(|it| {
            let ty = Ty::from(it.clone());
            ty != self.shallow_resolve(&ty)
        })
    }

    /// Return true if `ty` was instantiated or unified with another type variable.
    pub fn is_type_var_affected(&self, ty: &TyVar) -> bool {
        self.var_unification_table.find_root(ty) != *ty
            || self.var_unification_table.find_value(ty).is_some()
    }
}

struct ShallowResolver<'a, 'db> {
    ctx: &'a RsInferenceContext<'db>,
}

impl ShallowResolver<'_, '_> {
    fn shallow_resolve(&self, ty: Ty) -> Ty {
        let TyKind::Infer(infer) = ty.kind() else {
            return ty;
        };
        match infer {
            TyInfer::IntVar(var) => match self.ctx.int_unification_table.find_value(var) {
                Some(value) => Ty::integer(value),
                None => ty,
            },
            TyInfer::FloatVar(var) => match self.ctx.float_unification_table.find_value(var) {
                Some(value) => Ty::float(value),
                None => ty,
            },
            TyInfer::TyVar(var) => match self.ctx.var_unification_table.find_value(var) {
                Some(value) => self.shallow_resolve(value),
                None => ty,
            },
        }
    }
}

impl TypeFolder for ShallowResolver<'_, '_> {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        self.shallow_resolve(ty)
    }

    fn fold_const(&mut self, const_: Const) -> Const {
        match const_.kind() {
            ConstKind::InferVar(var) => self
                .ctx
                .const_unification_table
                .find_value(var)
                .unwrap_or(const_),
            _ => const_,
        }
    }
}

struct OpportunisticVarResolver<'a, 'db> {
    ctx: &'a RsInferenceContext<'db>,
}

impl TypeFolder for OpportunisticVarResolver<'_, '_> {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        if !ty.needs_infer() {
            return ty;
        }
        let res = self.ctx.shallow_resolve(&ty);
        res.super_fold_with(self)
    }

    fn fold_const(&mut self, const_: Const) -> Const {
        if !const_.has_ct_infer() {
            return const_;
        }
        let res = self.ctx.shallow_resolve(&const_);
        res.super_fold_with(self)
    }
}

struct FullTypeResolver<'a, 'db> {
    ctx: &'a RsInferenceContext<'db>,
}

impl TypeFolder for FullTypeResolver<'_, '_> {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        if !ty.needs_infer() {
            return ty;
        }
        let res = self.ctx.shallow_resolve(&ty);
        if matches!(res.kind(), TyKind::Infer(_)) {
            Ty::unknown()
        } else {
            res.super_fold_with(self)
        }
    }

    fn fold_const(&mut self, const_: Const) -> Const {
        resolve_const_var_or_unknown(self.ctx, const_)
    }
}

pub(super) struct FullTypeWithOriginsResolver<'a, 'db> {
    pub(super) ctx: &'a RsInferenceContext<'db>,
}

impl TypeFolder for FullTypeWithOriginsResolver<'_, '_> {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        if !ty.needs_infer() {
            return ty;
        }
        let res = self.ctx.shallow_resolve(&ty);
        match res.kind() {
            TyKind::Unknown => match ty.kind() {
                TyKind::Infer(TyInfer::TyVar(var)) => type_parameter_origin(var),
                _ => Ty::unknown(),
            },
            TyKind::Infer(TyInfer::TyVar(var)) => type_parameter_origin(var),
            TyKind::Infer(_) => Ty::unknown(),
            _ => res.super_fold_with(self),
        }
    }

    fn fold_const(&mut self, const_: Const) -> Const {
        resolve_const_var_or_unknown(self.ctx, const_)
    }
}

/// The origin of `var` if it is a type parameter, `TyUnknown` otherwise.
fn type_parameter_origin(var: &TyVar) -> Ty {
    match &var.origin {
        Some(origin) if matches!(origin.kind(), TyKind::TypeParameter(_)) => origin.clone(),
        _ => Ty::unknown(),
    }
}

fn resolve_const_var_or_unknown(ctx: &RsInferenceContext<'_>, const_: Const) -> Const {
    match const_.kind() {
        ConstKind::InferVar(var) => ctx
            .const_unification_table
            .find_value(var)
            .unwrap_or_else(Const::unknown),
        _ => const_,
    }
}

struct UnresolvedTypeVarsVisitor<'a, 'db> {
    ctx: &'a RsInferenceContext<'db>,
}

impl TypeVisitor for UnresolvedTypeVarsVisitor<'_, '_> {
    fn visit_ty(&mut self, ty: &Ty) -> bool {
        let resolved_ty = self.ctx.shallow_resolve(ty);
        match resolved_ty.kind() {
            TyKind::Infer(_) => true,
            _ if resolved_ty.has_ty_infer() => resolved_ty.super_visit_with(self),
            _ => false,
        }
    }
}
