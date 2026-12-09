//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ConvertTypeReferenceFix.kt

use rover_base::bundle::RsBundle;
use rover_core::presentation::TypeRenderingExt;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsTypeReference;
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxHashSet;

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
        ty.render(
            db,
            None,
            usize::MAX,
            "<unknown>",
            "<anonymous>",
            "'<unknown>",
            "<unknown>",
            "{integer}",
            "{float}",
            &FxHashSet::default(),
            true,
            false,
            true,
            true,
        )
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
        let factory = RsPsiFactory::new();
        let Some(type_) = factory.try_create_type(&self.ty.render_insertion_safe_default(ctx.db))
        else {
            return;
        };
        let Some(reference) = element.try_syntax_node(ctx.db) else {
            return;
        };
        let mut editor = SyntaxEditor::new(reference.syntax().clone());
        editor.replace(reference.syntax().clone(), type_.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot change the type: {error}");
        }
    }
}
