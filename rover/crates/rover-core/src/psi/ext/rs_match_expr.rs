//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMatchExpr.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsMatchArm, RsMatchExpr};

use crate::psi::element::PsiNode;

pub trait RsMatchExprExt {
    fn arms(&self, db: &RoverDb) -> Vec<PsiNode<RsMatchArm>>;
}

impl RsMatchExprExt for PsiNode<RsMatchExpr> {
    fn arms(&self, db: &RoverDb) -> Vec<PsiNode<RsMatchArm>> {
        self.syntax_node(db)
            .match_body()
            .map(|body| body.match_arm_list().map(PsiNode::new).collect())
            .unwrap_or_default()
    }
}
