//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMatchExpr.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsMatchArm, RsMatchExpr};

use crate::psi::element::PsiNode;

pub trait RsMatchExprExt {
    fn arms(&self, db: &RoverDb) -> Vec<PsiNode<RsMatchArm>>;
}

impl RsMatchExprExt for PsiNode<RsMatchExpr> {
    fn arms(&self, db: &RoverDb) -> Vec<PsiNode<RsMatchArm>> {
        todo!()
    }
}
