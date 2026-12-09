//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ConvertToTyUsingFromTraitFix.kt

use rover_core::psi::element::PsiNode;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExpr;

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
        todo!()
    }
}
