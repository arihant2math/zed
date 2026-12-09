//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddAsTyFix.kt

use rover_base::bundle::RsBundle;
use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::psi::element::PsiNode;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExpr;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Casts an expression to `ty` with `as`.
#[derive(Debug, Clone)]
pub struct AddAsTyFix {
    expr: PsiNode<RsExpr>,
    ty: Ty,
    short_presentable_ty: String,
}

impl AddAsTyFix {
    pub fn new(db: &RoverDb, expr: PsiNode<RsExpr>, ty: Ty) -> AddAsTyFix {
        let short_presentable_ty = ty.short_presentable_text(db);
        AddAsTyFix {
            expr,
            ty,
            short_presentable_ty,
        }
    }
}

impl RsQuickFixBase for AddAsTyFix {
    type Element = PsiNode<RsExpr>;

    fn element(&self) -> &PsiNode<RsExpr> {
        &self.expr
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.add.safe.cast", &[])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.safe.cast.to", &[&self.short_presentable_ty])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsExpr>) {
        todo!()
    }
}
