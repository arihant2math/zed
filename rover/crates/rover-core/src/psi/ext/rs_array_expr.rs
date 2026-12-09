//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsArrayExpr.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsArrayExpr, RsExpr};

use crate::psi::element::PsiNode;

pub trait RsArrayExprExt {
    /// The initializer of `[initializer; size]`.
    fn initializer(&self, db: &RoverDb) -> Option<PsiNode<RsExpr>>;

    /// The size of `[initializer; size]`.
    fn size_expr(&self, db: &RoverDb) -> Option<PsiNode<RsExpr>>;

    /// The elements of `[a, b, c]`, `None` for `[initializer; size]`.
    fn array_elements(&self, db: &RoverDb) -> Option<Vec<PsiNode<RsExpr>>>;
}

impl RsArrayExprExt for PsiNode<RsArrayExpr> {
    fn initializer(&self, db: &RoverDb) -> Option<PsiNode<RsExpr>> {
        todo!()
    }

    fn size_expr(&self, db: &RoverDb) -> Option<PsiNode<RsExpr>> {
        todo!()
    }

    fn array_elements(&self, db: &RoverDb) -> Option<Vec<PsiNode<RsExpr>>> {
        todo!()
    }
}
