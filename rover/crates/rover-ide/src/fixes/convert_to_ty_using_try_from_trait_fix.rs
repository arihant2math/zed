//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ConvertToTyUsingTryFromTraitFix.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsRetType};

use crate::fixes::convert_to_ty_using_trait_fix::ConvertToTyUsingTraitFix;
use crate::fixes::rs_quick_fix_base::{RsQuickFixBase, delegate_rs_quick_fix};
use crate::framework::action::ActionContext;

/// Builds the expression converting `expr` to `ty`.
pub type FromCallMaker = fn(&RoverDb, &RsPsiFactory, &RsExpr, &Ty) -> RsExpr;

const TRY_FROM_TRAIT: &str = "TryFrom";

const FROM_STR_TRAIT: &str = "FromStr";

/// `ty::try_from(expr)`.
fn try_from_call_maker(db: &RoverDb, psi_factory: &RsPsiFactory, expr: &RsExpr, ty: &Ty) -> RsExpr {
    todo!()
}

/// `expr.parse()`.
fn parse_call_maker(db: &RoverDb, psi_factory: &RsPsiFactory, expr: &RsExpr, ty: &Ty) -> RsExpr {
    todo!()
}

/// Converts an expression to `ty` with the conversion `from_call_maker` builds by the fallible
/// trait `trait_name`. Neither the existence of the trait, nor its implementation for `ty`,
/// nor the built code is checked.
#[derive(Debug, Clone)]
pub struct ConvertToTyUsingTryTraitFix {
    base: ConvertToTyUsingTraitFix,
    ty: Ty,
    from_call_maker: FromCallMaker,
}

impl ConvertToTyUsingTryTraitFix {
    pub fn new(
        db: &RoverDb,
        expr: PsiNode<RsExpr>,
        ty: Ty,
        trait_name: &str,
        from_call_maker: FromCallMaker,
    ) -> ConvertToTyUsingTryTraitFix {
        let base = ConvertToTyUsingTraitFix::new_ty(db, expr, &ty, trait_name);
        ConvertToTyUsingTryTraitFix {
            base,
            ty,
            from_call_maker,
        }
    }

    pub fn ty(&self) -> &Ty {
        &self.ty
    }

    /// Builds the conversion of `element` to the target type.
    pub fn make_from_call(
        &self,
        db: &RoverDb,
        psi_factory: &RsPsiFactory,
        element: &PsiNode<RsExpr>,
    ) -> RsExpr {
        todo!()
    }

    /// Replaces `expr` with `from_call`.
    pub fn add_from_call(
        &self,
        ctx: &mut ActionContext<'_>,
        psi_factory: &RsPsiFactory,
        expr: &PsiNode<RsExpr>,
        from_call: RsExpr,
    ) {
        todo!()
    }
}

impl RsQuickFixBase for ConvertToTyUsingTryTraitFix {
    type Element = PsiNode<RsExpr>;

    fn element(&self) -> &PsiNode<RsExpr> {
        self.base.expr()
    }

    fn family_name(&self) -> String {
        self.base.family_name()
    }

    fn text(&self) -> String {
        self.base.text()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsExpr>) {
        todo!()
    }
}

/// Like [`ConvertToTyUsingTryTraitFix`], but also unwraps the result: with `?` if the
/// enclosing function or closure returns a `Result` whose error type `err_ty` converts into,
/// with `unwrap()` otherwise.
#[derive(Debug, Clone)]
pub struct ConvertToTyUsingTryTraitAndUnpackFix {
    base: ConvertToTyUsingTryTraitFix,
    err_ty: Ty,
}

impl ConvertToTyUsingTryTraitAndUnpackFix {
    pub fn new(
        db: &RoverDb,
        expr: PsiNode<RsExpr>,
        ty: Ty,
        err_ty: Ty,
        trait_name: &str,
        from_call_maker: FromCallMaker,
    ) -> ConvertToTyUsingTryTraitAndUnpackFix {
        ConvertToTyUsingTryTraitAndUnpackFix {
            base: ConvertToTyUsingTryTraitFix::new(db, expr, ty, trait_name, from_call_maker),
            err_ty,
        }
    }

    /// Replaces `expr` with `from_call?` or `from_call.unwrap()`.
    pub fn add_from_call(
        &self,
        ctx: &mut ActionContext<'_>,
        psi_factory: &RsPsiFactory,
        expr: &PsiNode<RsExpr>,
        from_call: RsExpr,
    ) {
        todo!()
    }

    fn find_parent_fn_or_lambda_ret_ty(&self, db: &RoverDb, element: &PsiNode<RsExpr>) -> Option<Ty> {
        todo!()
    }

    fn find_parent_function_or_lambda_rs_ret_type(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsExpr>,
    ) -> Option<PsiNode<RsRetType>> {
        todo!()
    }

    /// Whether `fn_ret_ty` is a `Result` whose error type implements `From<err_ty>`.
    fn is_fn_ret_ty_result_and_match_err_ty(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsExpr>,
        fn_ret_ty: &Ty,
    ) -> bool {
        todo!()
    }
}

impl RsQuickFixBase for ConvertToTyUsingTryTraitAndUnpackFix {
    type Element = PsiNode<RsExpr>;

    fn element(&self) -> &PsiNode<RsExpr> {
        self.base.element()
    }

    fn family_name(&self) -> String {
        RsQuickFixBase::family_name(&self.base)
    }

    fn text(&self) -> String {
        RsQuickFixBase::text(&self.base)
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsExpr>) {
        todo!()
    }
}

/// Converts an expression to `Result<ty, _>` with `ty::try_from(expr)`.
#[derive(Debug, Clone)]
pub struct ConvertToTyUsingTryFromTraitFix(ConvertToTyUsingTryTraitFix);

impl ConvertToTyUsingTryFromTraitFix {
    pub fn new(db: &RoverDb, expr: PsiNode<RsExpr>, ty: Ty) -> ConvertToTyUsingTryFromTraitFix {
        ConvertToTyUsingTryFromTraitFix(ConvertToTyUsingTryTraitFix::new(
            db,
            expr,
            ty,
            TRY_FROM_TRAIT,
            try_from_call_maker,
        ))
    }
}

delegate_rs_quick_fix!(ConvertToTyUsingTryFromTraitFix => 0: ConvertToTyUsingTryTraitFix);

/// Converts an expression to `ty` with `ty::try_from(expr)?` if possible, with
/// `ty::try_from(expr).unwrap()` otherwise.
#[derive(Debug, Clone)]
pub struct ConvertToTyUsingTryFromTraitAndUnpackFix(ConvertToTyUsingTryTraitAndUnpackFix);

impl ConvertToTyUsingTryFromTraitAndUnpackFix {
    pub fn new(
        db: &RoverDb,
        expr: PsiNode<RsExpr>,
        ty: Ty,
        err_ty: Ty,
    ) -> ConvertToTyUsingTryFromTraitAndUnpackFix {
        ConvertToTyUsingTryFromTraitAndUnpackFix(ConvertToTyUsingTryTraitAndUnpackFix::new(
            db,
            expr,
            ty,
            err_ty,
            TRY_FROM_TRAIT,
            try_from_call_maker,
        ))
    }
}

delegate_rs_quick_fix!(
    ConvertToTyUsingTryFromTraitAndUnpackFix => 0: ConvertToTyUsingTryTraitAndUnpackFix
);

/// Converts a string expression to `Result<ty, _>` with `str_expr.parse()`.
#[derive(Debug, Clone)]
pub struct ConvertToTyUsingFromStrFix(ConvertToTyUsingTryTraitFix);

impl ConvertToTyUsingFromStrFix {
    pub fn new(db: &RoverDb, str_expr: PsiNode<RsExpr>, ty: Ty) -> ConvertToTyUsingFromStrFix {
        ConvertToTyUsingFromStrFix(ConvertToTyUsingTryTraitFix::new(
            db,
            str_expr,
            ty,
            FROM_STR_TRAIT,
            parse_call_maker,
        ))
    }
}

delegate_rs_quick_fix!(ConvertToTyUsingFromStrFix => 0: ConvertToTyUsingTryTraitFix);

/// Converts a string expression to `ty` with `str_expr.parse()?` if possible, with
/// `str_expr.parse().unwrap()` otherwise.
#[derive(Debug, Clone)]
pub struct ConvertToTyUsingFromStrAndUnpackFix(ConvertToTyUsingTryTraitAndUnpackFix);

impl ConvertToTyUsingFromStrAndUnpackFix {
    pub fn new(
        db: &RoverDb,
        str_expr: PsiNode<RsExpr>,
        ty: Ty,
        err_ty: Ty,
    ) -> ConvertToTyUsingFromStrAndUnpackFix {
        ConvertToTyUsingFromStrAndUnpackFix(ConvertToTyUsingTryTraitAndUnpackFix::new(
            db,
            str_expr,
            ty,
            err_ty,
            FROM_STR_TRAIT,
            parse_call_maker,
        ))
    }
}

delegate_rs_quick_fix!(
    ConvertToTyUsingFromStrAndUnpackFix => 0: ConvertToTyUsingTryTraitAndUnpackFix
);
