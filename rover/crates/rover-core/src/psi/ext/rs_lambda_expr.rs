//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsLambdaExpr.kt

use rover_db::RoverDb;
use rover_syntax::ast_traits::{AstNode, support};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExpr, RsLambdaExpr, RsValueParameter};
use rover_syntax::red::SyntaxToken;

use crate::psi::element::PsiNode;
use crate::types::extensions::ExtensionsRsExprExt;
use crate::types::ty::{Ty, TyClosure, TyFunctionDef, TyFunctionPointer, TyKind};

pub trait RsLambdaExprExt {
    /// The `async` keyword.
    fn async_(&self, db: &RoverDb) -> Option<SyntaxToken>;

    fn is_async(&self, db: &RoverDb) -> bool {
        self.async_(db).is_some()
    }

    fn is_const(&self, db: &RoverDb) -> bool;

    fn value_parameters(&self, db: &RoverDb) -> Vec<PsiNode<RsValueParameter>>;

    /// The return type of the inferred closure type.
    fn return_type(&self, db: &RoverDb) -> Option<Ty>;
}

impl RsLambdaExprExt for PsiNode<RsLambdaExpr> {
    fn async_(&self, db: &RoverDb) -> Option<SyntaxToken> {
        support::token(self.syntax_node(db).syntax(), SyntaxKind::ASYNC.raw())
    }

    fn is_const(&self, db: &RoverDb) -> bool {
        self.syntax_node(db).const_().is_some()
    }

    fn value_parameters(&self, db: &RoverDb) -> Vec<PsiNode<RsValueParameter>> {
        self.value_parameter_list(db)
            .map(|list| list.value_parameter_list(db))
            .unwrap_or_default()
    }

    fn return_type(&self, db: &RoverDb) -> Option<Ty> {
        let expr = self.cast::<RsExpr>()?;
        match expr.type_(db).kind() {
            TyKind::FunctionDef(TyFunctionDef { fn_sig, .. })
            | TyKind::FunctionPointer(TyFunctionPointer { fn_sig, .. })
            | TyKind::Closure(TyClosure { fn_sig, .. }) => Some(fn_sig.ret_type.clone()),
            _ => None,
        }
    }
}
