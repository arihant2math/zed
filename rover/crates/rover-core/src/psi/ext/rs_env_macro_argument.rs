//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsEnvMacroArgument.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsEnvMacroArgument, RsExpr};

use crate::psi::element::PsiNode;

pub trait RsEnvMacroArgumentExt {
    /// The expression of the environment variable name.
    fn variable_name_expr(&self, db: &RoverDb) -> Option<PsiNode<RsExpr>>;
}

impl RsEnvMacroArgumentExt for PsiNode<RsEnvMacroArgument> {
    fn variable_name_expr(&self, db: &RoverDb) -> Option<PsiNode<RsExpr>> {
        self.expr_list(db).into_iter().next()
    }
}
