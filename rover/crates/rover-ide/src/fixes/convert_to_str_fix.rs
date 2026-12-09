//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ConvertToStrFix.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsExpr;

use crate::fixes::convert_to_ty_fix::{ConvertToTyFix, replace_node};
use crate::fixes::rs_quick_fix_base::{RsQuickFixBase, delegate_rs_quick_fix};
use crate::framework::action::ActionContext;

/// Adds an `as_str()`-like method call to an expression, without checking that the expression
/// is a `String`.
#[derive(Debug, Clone)]
pub struct ConvertToStrFix {
    base: ConvertToTyFix,
    str_method_name: String,
}

impl ConvertToStrFix {
    pub fn new(
        expr: PsiNode<RsExpr>,
        str_type_name: &str,
        str_method_name: &str,
    ) -> ConvertToStrFix {
        ConvertToStrFix {
            base: ConvertToTyFix::new(
                expr,
                str_type_name.to_owned(),
                format!("`{str_method_name}` method"),
            ),
            str_method_name: str_method_name.to_owned(),
        }
    }
}

impl RsQuickFixBase for ConvertToStrFix {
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
        let call = RsPsiFactory::new().create_no_args_method_call(&expr, &self.str_method_name);
        replace_node(ctx, expr.syntax().clone(), call.syntax().clone());
    }
}

/// Converts a `String` expression to `&str` with `as_str()`.
#[derive(Debug, Clone)]
pub struct ConvertToImmutableStrFix(ConvertToStrFix);

impl ConvertToImmutableStrFix {
    pub fn new(expr: PsiNode<RsExpr>) -> ConvertToImmutableStrFix {
        ConvertToImmutableStrFix(ConvertToStrFix::new(expr, "&str", "as_str"))
    }
}

delegate_rs_quick_fix!(ConvertToImmutableStrFix => 0: ConvertToStrFix);

/// Converts a `String` expression to `&mut str` with `as_mut_str()`.
#[derive(Debug, Clone)]
pub struct ConvertToMutStrFix(ConvertToStrFix);

impl ConvertToMutStrFix {
    pub fn new(expr: PsiNode<RsExpr>) -> ConvertToMutStrFix {
        ConvertToMutStrFix(ConvertToStrFix::new(expr, "&mut str", "as_mut_str"))
    }
}

delegate_rs_quick_fix!(ConvertToMutStrFix => 0: ConvertToStrFix);
