//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ConvertToTyUsingTraitFix.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsExpr;

use crate::fixes::convert_to_ty_fix::{ConvertToTyFix, replace_node};
use crate::fixes::rs_quick_fix_base::{RsQuickFixBase, delegate_rs_quick_fix};
use crate::framework::action::ActionContext;

/// What the conversions by a trait share: the text names the trait.
#[derive(Debug, Clone)]
pub struct ConvertToTyUsingTraitFix {
    base: ConvertToTyFix,
}

impl ConvertToTyUsingTraitFix {
    pub fn new(
        expr: PsiNode<RsExpr>,
        ty_name: String,
        trait_name: &str,
    ) -> ConvertToTyUsingTraitFix {
        ConvertToTyUsingTraitFix {
            base: ConvertToTyFix::new(expr, ty_name, format!("`{trait_name}` trait")),
        }
    }

    pub fn new_ty(
        db: &RoverDb,
        expr: PsiNode<RsExpr>,
        ty: &Ty,
        trait_name: &str,
    ) -> ConvertToTyUsingTraitFix {
        ConvertToTyUsingTraitFix {
            base: ConvertToTyFix::new_ty(db, expr, ty, format!("`{trait_name}` trait")),
        }
    }

    pub fn expr(&self) -> &PsiNode<RsExpr> {
        self.base.expr()
    }

    pub fn family_name(&self) -> String {
        self.base.family_name()
    }

    pub fn text(&self) -> String {
        self.base.text()
    }
}

/// Converts an expression by calling the no-argument method `method_name` of a trait on it.
/// Neither the type of the expression nor the validity of the call is checked; the trait and
/// the target type only name the fix.
#[derive(Debug, Clone)]
pub struct ConvertToTyUsingTraitMethodFix {
    base: ConvertToTyUsingTraitFix,
    method_name: String,
}

impl ConvertToTyUsingTraitMethodFix {
    pub fn new(
        expr: PsiNode<RsExpr>,
        ty_name: String,
        trait_name: &str,
        method_name: &str,
    ) -> ConvertToTyUsingTraitMethodFix {
        ConvertToTyUsingTraitMethodFix {
            base: ConvertToTyUsingTraitFix::new(expr, ty_name, trait_name),
            method_name: method_name.to_owned(),
        }
    }

    pub fn new_ty(
        db: &RoverDb,
        expr: PsiNode<RsExpr>,
        ty: &Ty,
        trait_name: &str,
        method_name: &str,
    ) -> ConvertToTyUsingTraitMethodFix {
        ConvertToTyUsingTraitMethodFix {
            base: ConvertToTyUsingTraitFix::new_ty(db, expr, ty, trait_name),
            method_name: method_name.to_owned(),
        }
    }
}

impl RsQuickFixBase for ConvertToTyUsingTraitMethodFix {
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
        let call = RsPsiFactory::new().create_no_args_method_call(&expr, &self.method_name);
        replace_node(ctx, expr.syntax().clone(), call.syntax().clone());
    }
}

macro_rules! trait_method_fixes {
    ($($(#[$meta:meta])* $name:ident($trait_name:literal, $method_name:literal);)+) => {
        $(
            $(#[$meta])*
            #[derive(Debug, Clone)]
            pub struct $name(ConvertToTyUsingTraitMethodFix);

            impl $name {
                pub fn new(db: &RoverDb, expr: PsiNode<RsExpr>, ty: &Ty) -> $name {
                    $name(ConvertToTyUsingTraitMethodFix::new_ty(
                        db,
                        expr,
                        ty,
                        $trait_name,
                        $method_name,
                    ))
                }
            }

            delegate_rs_quick_fix!($name => 0: ConvertToTyUsingTraitMethodFix);
        )+
    };
}

trait_method_fixes! {
    /// Converts an expression to the borrowed type with `borrow()`.
    ConvertToBorrowedTyFix("Borrow", "borrow");
    /// Converts an expression to the mutably borrowed type with `borrow_mut()`.
    ConvertToBorrowedTyWithMutFix("BorrowMut", "borrow_mut");
    /// Converts an expression to the mutable reference type with `as_mut()`.
    ConvertToMutTyFix("AsMut", "as_mut");
    /// Converts an expression to the reference type with `as_ref()`.
    ConvertToRefTyFix("AsRef", "as_ref");
    /// Converts an expression to the owned type with `to_owned()`.
    ConvertToOwnedTyFix("ToOwned", "to_owned");
}

/// Adds a `to_string()` call to an expression, without checking that the call is valid.
#[derive(Debug, Clone)]
pub struct ConvertToStringFix(ConvertToTyUsingTraitMethodFix);

impl ConvertToStringFix {
    pub fn new(expr: PsiNode<RsExpr>) -> ConvertToStringFix {
        ConvertToStringFix(ConvertToTyUsingTraitMethodFix::new(
            expr,
            "String".to_owned(),
            "ToString",
            "to_string",
        ))
    }
}

delegate_rs_quick_fix!(ConvertToStringFix => 0: ConvertToTyUsingTraitMethodFix);
