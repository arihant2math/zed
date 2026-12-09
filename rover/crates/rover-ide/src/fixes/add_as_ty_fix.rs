//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddAsTyFix.kt

use rover_base::bundle::RsBundle;
use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsExpr;
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxHashSet;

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
        RsBundle::message(
            "intention.name.add.safe.cast.to",
            &[&self.short_presentable_ty],
        )
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsExpr>) {
        let db = ctx.db;
        let context = AnyRsElement::from_psi_node(element.upcast());
        let ty_text = self.ty.render_insertion_safe(
            db,
            context.as_ref(),
            usize::MAX,
            &FxHashSet::default(),
            true,
            false,
            true,
            true,
        );
        let expr = element.syntax_node(db);
        let cast = RsPsiFactory::new().create_cast_expr(&expr, &ty_text);
        let mut editor = SyntaxEditor::new(expr.syntax().clone());
        editor.replace(expr.syntax().clone(), cast.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot add a cast to `{ty_text}`: {error}");
        }
    }
}
