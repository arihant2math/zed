//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ConvertToTyUsingFromTraitFix.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsExpr;

use crate::fixes::convert_to_ty_fix::{render_ty, replace_node};
use crate::fixes::convert_to_ty_using_trait_fix::ConvertToTyUsingTraitFix;
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Converts an expression to `ty` with `ty::from(expr)`.
#[derive(Debug, Clone)]
pub struct ConvertToTyUsingFromTraitFix {
    base: ConvertToTyUsingTraitFix,
    ty: Ty,
}

impl ConvertToTyUsingFromTraitFix {
    pub fn new(db: &RoverDb, expr: PsiNode<RsExpr>, ty: Ty) -> ConvertToTyUsingFromTraitFix {
        let base = ConvertToTyUsingTraitFix::new_ty(db, expr, &ty, "From");
        ConvertToTyUsingFromTraitFix { base, ty }
    }
}

impl RsQuickFixBase for ConvertToTyUsingFromTraitFix {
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
        let db = ctx.db;
        let expr = element.syntax_node(db);
        let call = RsPsiFactory::new().create_assoc_function_call(
            &render_ty(db, &self.ty, false),
            "from",
            [&expr],
        );
        replace_node(ctx, expr.syntax().clone(), call.syntax().clone());
    }
}
