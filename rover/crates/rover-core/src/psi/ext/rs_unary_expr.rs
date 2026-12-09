//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsUnaryExpr.kt

use rover_db::RoverDb;
use rover_syntax::ast_traits::support;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsUnaryExpr;
use rover_syntax::red::SyntaxToken;

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsExprRsUnaryExprExt, UnaryOperator};

pub trait RsUnaryExprExt {
    /// `*a`
    fn is_dereference(&self, db: &RoverDb) -> bool;

    /// The `raw` keyword of `&raw const a` and `&raw mut a`.
    fn raw(&self, db: &RoverDb) -> Option<SyntaxToken>;
}

impl RsUnaryExprExt for PsiNode<RsUnaryExpr> {
    fn is_dereference(&self, db: &RoverDb) -> bool {
        self.operator_type(db) == UnaryOperator::Deref
    }

    fn raw(&self, db: &RoverDb) -> Option<SyntaxToken> {
        support::token(&self.syntax(db), SyntaxKind::RAW.raw())
    }
}
