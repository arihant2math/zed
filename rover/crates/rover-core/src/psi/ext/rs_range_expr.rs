//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsRangeExpr.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsRangeExpr};
use rover_syntax::red::SyntaxToken;

use crate::psi::element::PsiNode;

pub trait RsRangeExprExt {
    /// `a..=b` or `a...b`
    fn is_inclusive(&self, db: &RoverDb) -> bool;

    /// `a..b`
    fn is_exclusive(&self, db: &RoverDb) -> bool;

    /// The `..`, `...` or `..=` token.
    fn op(&self, db: &RoverDb) -> Option<SyntaxToken>;

    /// The bound before the operator.
    fn start(&self, db: &RoverDb) -> Option<PsiNode<RsExpr>>;

    /// The bound after the operator.
    fn end(&self, db: &RoverDb) -> Option<PsiNode<RsExpr>>;
}

impl RsRangeExprExt for PsiNode<RsRangeExpr> {
    fn is_inclusive(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_exclusive(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn op(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }

    fn start(&self, db: &RoverDb) -> Option<PsiNode<RsExpr>> {
        todo!()
    }

    fn end(&self, db: &RoverDb) -> Option<PsiNode<RsExpr>> {
        todo!()
    }
}
