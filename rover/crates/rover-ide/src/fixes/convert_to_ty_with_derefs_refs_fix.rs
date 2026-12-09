//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ConvertToTyWithDerefsRefsFix.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ty::{Mutability, Ty};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsExpr;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::convert_to_ty_fix::ConvertToTyFix;
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// A number of dereferences followed by references of the given mutabilities.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DerefRefPath {
    pub derefs: usize,
    pub refs: Vec<Mutability>,
}

impl DerefRefPath {
    pub fn new(derefs: usize, refs: Vec<Mutability>) -> DerefRefPath {
        DerefRefPath { derefs, refs }
    }
}

/// Applies the dereferences and then the references of a [`DerefRefPath`] to an expression.
/// The resulting code is not checked.
#[derive(Debug, Clone)]
pub struct ConvertToTyWithDerefsRefsFix {
    base: ConvertToTyFix,
    path: DerefRefPath,
}

impl ConvertToTyWithDerefsRefsFix {
    pub fn new(
        db: &RoverDb,
        expr: PsiNode<RsExpr>,
        ty: &Ty,
        path: DerefRefPath,
    ) -> ConvertToTyWithDerefsRefsFix {
        let base = ConvertToTyFix::new_ty(db, expr, ty, format_refs(&path));
        ConvertToTyWithDerefsRefsFix { base, path }
    }
}

impl RsQuickFixBase for ConvertToTyWithDerefsRefsFix {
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
        let Some(expr) = element.try_syntax_node(ctx.db) else {
            return;
        };
        let psi_factory = RsPsiFactory::new();
        let dereferenced = psi_factory.create_deref_expr(&expr, self.path.derefs);
        let converted = create_ref_expr(&psi_factory, &dereferenced, &self.path.refs);
        let mut editor = SyntaxEditor::new(expr.syntax().clone());
        editor.replace(expr.syntax().clone(), converted.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot convert the expression: {error}");
        }
    }
}

/// `expr` behind references of the given mutabilities.
fn create_ref_expr(psi_factory: &RsPsiFactory, expr: &RsExpr, muts: &[Mutability]) -> RsExpr {
    if muts.is_empty() {
        return expr.clone();
    }
    let refs: String = muts
        .iter()
        .map(|mutability| if mutability.is_mut() { "&mut " } else { "&" })
        .collect();
    let text = expr.syntax().text();
    match expr {
        RsExpr::BinaryExpr(_) | RsExpr::CastExpr(_) => {
            psi_factory.create_expression(&format!("{refs}({text})"))
        }
        _ => psi_factory.create_expression(&format!("{refs}{text}")),
    }
}

/// The prefix applying `path`, e.g. `&mut **`.
fn format_refs(path: &DerefRefPath) -> String {
    let mut refs: String = path
        .refs
        .iter()
        .map(|mutability| if mutability.is_mut() { "&mut " } else { "&" })
        .collect();
    refs.push_str(&"*".repeat(path.derefs));
    refs.trim_end().to_owned()
}
