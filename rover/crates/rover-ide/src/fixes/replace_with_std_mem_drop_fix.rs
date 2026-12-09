//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ReplaceWithStdMemDropFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::RsExprExt;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsCallExpr, RsDotExpr, RsExpr, RsMethodCall};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces an explicit `Drop::drop` call, `Foo::drop(&mut x)` or `x.drop()`, with
/// `std::mem::drop(x)`.
#[derive(Debug, Clone)]
pub struct ReplaceWithStdMemDropFix {
    call: PsiNode<RsNode>,
}

impl ReplaceWithStdMemDropFix {
    pub fn new(call: PsiNode<RsNode>) -> ReplaceWithStdMemDropFix {
        ReplaceWithStdMemDropFix { call }
    }

    fn create_std_mem_drop_call(&self, psi_factory: &RsPsiFactory, args: &[RsExpr]) -> RsCallExpr {
        psi_factory.create_function_call_iterable("std::mem::drop", args)
    }
}

impl RsQuickFixBase for ReplaceWithStdMemDropFix {
    type Element = PsiNode<RsNode>;

    fn element(&self) -> &PsiNode<RsNode> {
        &self.call
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.replace.with.std.mem.drop", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsNode>) {
        let db = ctx.db;
        let syntax = element.syntax(db);
        let (old, args) = if let Some(call) = RsCallExpr::cast(syntax.clone()) {
            let args: Vec<RsExpr> = call
                .value_argument_list()
                .map(|list| list.expr_list().collect())
                .unwrap_or_default();
            let drop_args = match args.as_slice() {
                // Change `Foo::drop(&mut x)` to `std::mem::drop(x)`
                // Convert correct code to correct code without the user manually removing `&mut `
                [arg] => {
                    let this = PsiNode::new(arg.clone()).unwrap_reference(db);
                    vec![this.syntax_node(db)]
                }
                // Change `Foo::drop(a, &b, &mut c)` to `std::mem::drop(a, &b, &mut c)`
                // (handles incorrect code gracefully)
                _ => args,
            };
            (syntax, drop_args)
        } else if let Some(method_call) = RsMethodCall::cast(syntax) {
            // RsMethodCall   -> drop()
            // RsDotExpr      -> foo.drop()
            // RsDotExpr.expr -> foo
            let Some(dot_expr) = method_call.syntax().parent().and_then(RsDotExpr::cast) else {
                return;
            };
            let Some(expr) = dot_expr.expr() else {
                return;
            };
            // args inside the drop method. Should be empty but check them just in case
            // (drop(x, y, z) -> x, y, z)
            let args = method_call
                .value_argument_list()
                .map(|list| list.expr_list());
            // Change `foo.drop()` to `std::mem::drop(foo)`, and
            // `foo.drop(a, &b, &mut c)` to `std::mem::drop(foo, a, &b, &mut c)`
            // (handles incorrect code gracefully)
            let drop_args = std::iter::once(expr)
                .chain(args.into_iter().flatten())
                .collect();
            (dot_expr.syntax().clone(), drop_args)
        } else {
            return;
        };

        let new = self.create_std_mem_drop_call(&RsPsiFactory::new(), &args);
        let mut editor = SyntaxEditor::new(old.root());
        editor.replace(old, new.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot replace the call with `std::mem::drop`: {error}");
        }
    }
}
