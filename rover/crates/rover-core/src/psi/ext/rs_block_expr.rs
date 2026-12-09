//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsBlockExpr.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsBlockExpr;

use crate::psi::element::PsiNode;

pub trait RsBlockExprExt {
    fn is_unsafe(&self, db: &RoverDb) -> bool;

    fn is_async(&self, db: &RoverDb) -> bool;

    fn is_try(&self, db: &RoverDb) -> bool;

    fn is_const(&self, db: &RoverDb) -> bool;
}

impl RsBlockExprExt for PsiNode<RsBlockExpr> {
    fn is_unsafe(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_async(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_try(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_const(&self, db: &RoverDb) -> bool {
        todo!()
    }
}
