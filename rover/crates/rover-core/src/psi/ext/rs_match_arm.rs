//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMatchArm.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsMatchArm, RsPat};

use crate::psi::element::PsiNode;

pub trait RsMatchArmExt {
    /// The alternatives of the pattern, the pattern itself if it is not an or-pattern.
    #[deprecated = "support `RsOrPat`"]
    fn pat_list(&self, db: &RoverDb) -> Vec<PsiNode<RsPat>>;
}

impl RsMatchArmExt for PsiNode<RsMatchArm> {
    fn pat_list(&self, db: &RoverDb) -> Vec<PsiNode<RsPat>> {
        let Some(pat) = self.syntax_node(db).pat() else {
            return Vec::new();
        };
        match pat {
            RsPat::OrPat(or_pat) => or_pat.pat_list().map(PsiNode::new).collect(),
            pat => vec![PsiNode::new(pat)],
        }
    }
}
