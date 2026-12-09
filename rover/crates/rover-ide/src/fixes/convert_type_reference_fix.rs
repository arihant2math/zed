//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ConvertTypeReferenceFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsTypeReference;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces the type of `identifier` with `ty`.
#[derive(Debug, Clone)]
pub struct ConvertTypeReferenceFix {
    reference: PsiNode<RsTypeReference>,
    identifier: String,
    ty: Ty,
    rendered_ty: String,
}

impl ConvertTypeReferenceFix {
    pub fn new(
        db: &RoverDb,
        reference: PsiNode<RsTypeReference>,
        identifier: String,
        ty: Ty,
    ) -> ConvertTypeReferenceFix {
        let rendered_ty = ConvertTypeReferenceFix::render_ty(db, &ty);
        ConvertTypeReferenceFix {
            reference,
            identifier,
            ty,
            rendered_ty,
        }
    }

    fn render_ty(db: &RoverDb, ty: &Ty) -> String {
        todo!()
    }
}

impl RsQuickFixBase for ConvertTypeReferenceFix {
    type Element = PsiNode<RsTypeReference>;

    fn element(&self) -> &PsiNode<RsTypeReference> {
        &self.reference
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.convert.type", &[])
    }

    fn text(&self) -> String {
        RsBundle::message(
            "intention.name.change.type.to2",
            &[&self.identifier, &self.rendered_ty],
        )
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsTypeReference>) {
        todo!()
    }
}
