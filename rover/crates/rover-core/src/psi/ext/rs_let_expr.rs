//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsLetExpr.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsLetExpr, RsPat};

use crate::psi::element::PsiNode;

pub trait RsLetExprExt {
    /// The alternatives of the pattern, the pattern itself if it is not an or-pattern.
    #[deprecated = "support `RsOrPat`"]
    fn pat_list(&self, db: &RoverDb) -> Option<Vec<PsiNode<RsPat>>>;
}

impl RsLetExprExt for PsiNode<RsLetExpr> {
    fn pat_list(&self, db: &RoverDb) -> Option<Vec<PsiNode<RsPat>>> {
        let pat = self.syntax_node(db).pat()?;
        Some(match pat {
            RsPat::OrPat(or_pat) => or_pat.pat_list().map(PsiNode::new).collect(),
            pat => vec![PsiNode::new(pat)],
        })
    }
}
