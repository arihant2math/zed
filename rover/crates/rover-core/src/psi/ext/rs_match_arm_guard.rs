//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMatchArmGuard.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsMatchArm, RsMatchArmGuard};

use crate::psi::element::PsiNode;

pub trait RsMatchArmGuardExt {
    fn parent_match_arm(&self, db: &RoverDb) -> PsiNode<RsMatchArm>;
}

impl RsMatchArmGuardExt for PsiNode<RsMatchArmGuard> {
    fn parent_match_arm(&self, db: &RoverDb) -> PsiNode<RsMatchArm> {
        self.parent(db)
            .and_then(|parent| parent.cast())
            .expect("invariant: a match arm guard is a child of a match arm")
    }
}
