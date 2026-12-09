//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ConvertToTyFix.kt

use rover_base::bundle::RsBundle;
use rover_core::presentation::TypeRenderingExt;
use rover_core::psi::element::PsiNode;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExpr;
use rover_syntax::red::SyntaxNode;
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxHashSet;

use crate::framework::action::ActionContext;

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
        ConvertToTyFix::new(expr, render_ty(db, ty, true), convert_subject)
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

/// Renders `ty` the way the user sees it, with or without its type arguments.
pub(crate) fn render_ty(db: &RoverDb, ty: &Ty, include_type_arguments: bool) -> String {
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
        include_type_arguments,
        false,
        true,
        true,
    )
}

/// Replaces `old` with `new` in the transaction of `ctx`.
pub(crate) fn replace_node(ctx: &mut ActionContext<'_>, old: SyntaxNode, new: SyntaxNode) {
    let mut editor = SyntaxEditor::new(old.clone());
    editor.replace(old, new);
    if let Err(error) = ctx.add_syntax_edit(editor) {
        tracing::error!("cannot apply the fix: {error}");
    }
}
