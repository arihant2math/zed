//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ConvertToTyFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExpr;

/// What the fixes converting an expression to another type share: the expression and the
/// text naming the target type and the means of conversion.
#[derive(Debug, Clone)]
pub struct ConvertToTyFix {
    expr: PsiNode<RsExpr>,
    ty_name: String,
    convert_subject: String,
}

impl ConvertToTyFix {
    pub fn new(expr: PsiNode<RsExpr>, ty_name: String, convert_subject: String) -> ConvertToTyFix {
        ConvertToTyFix {
            expr,
            ty_name,
            convert_subject,
        }
    }

    /// The conversion to `ty`, named by its rendering.
    pub fn new_ty(
        db: &RoverDb,
        expr: PsiNode<RsExpr>,
        ty: &Ty,
        convert_subject: String,
    ) -> ConvertToTyFix {
        todo!()
    }

    pub fn expr(&self) -> &PsiNode<RsExpr> {
        &self.expr
    }

    pub fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.convert.to.type", &[])
    }

    pub fn text(&self) -> String {
        RsBundle::message(
            "intention.name.convert.to.using",
            &[&self.ty_name, &self.convert_subject],
        )
    }
}
